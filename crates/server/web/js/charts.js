// Chart Builder: three panes like a BI tool's visualizations pane.
//   Data (left)      source picker, search, typed fields grouped Measures / Dimensions / Time / Location
//   Canvas (centre)  elevated card with inline title, status, playback and a friendly empty state
//   Visualize (right) Build | Format | Story tabs; Build = suggestions, visual-type gallery, field wells
// State maps 1:1 onto the kalq-viz ChartSpec via chart-state.js.

import { warningBox } from "./ui.js";
import { apiFetch, debounce, isDarkTheme, slugifyChartName, toast, validChartName } from "./api.js";
import { attachChartData } from "./chartdata.js";
import { CHANNEL_DEFS, KIND_LABELS, MARK_GROUPS, MARK_ICONS, MARKS, MARKS_3D, MARKS_MULTI, channelsFor, wellsFor } from "./chart-marks.js";
import { chartHintText, formatSamplingBadge, initialChartState, reduceChartState, SINGLE_CHANNELS } from "./chart-state.js";
import { KIND_GLYPH, KIND_NAME, SECTIONS, bestWell, compat, fieldInfos, sectionOf, suggestVisuals } from "./chart-kinds.js";
import { closePopover, openPopover, row, section, selectEl } from "./popover.js";
import { SVG_3D_NOTE, exportHtmlSpec, exportPng, exportSvg, enhanceDashboardCards } from "./chart-export.js";
import { encodingPanel, exportPanel, storyPanel, stylePanel, TIMEUNITS } from "./chart-panels.js";
import { hideTimeline, polishOption } from "./chart-fix.js";
import { ensureGl, glLoaded, needsGl } from "./gl.js";
import { openVisualEditor, visualIconSrc } from "./visual-editor.js";

const SINGLE = SINGLE_CHANNELS;
const NUMERIC_AGGS = ["sum", "avg", "mean", "median", "stddev"];
const YEARISH = /year|yr|period|month|quarter|week|day|date|time|season|vintage|cohort|hour/i;
const LAYOUT_KEY = "kalq-cbx-layout";
const PICK_MSG = "Pick fields for X and Y to preview a chart";
const CUSTOM_MSG = "Write an ECharts option to preview it";

/** Date/timestamp columns, or integer columns that look like a year/period. */
export function isTimeCompatible(col) {
  const u = String(col?.type || "").toUpperCase();
  if (/DATE|TIMESTAMP/.test(u)) return true;
  if (/INT/.test(u)) return YEARISH.test(col.name);
  return false;
}

export const isDateType = (col) => /DATE|TIMESTAMP/.test(String(col?.type || "").toUpperCase());
const isTextType = (t) => /CHAR|TEXT|STRING|BOOL/.test(String(t || "").toUpperCase());
const isNumType = (t) => /INT|DOUBLE|FLOAT|REAL|DECIMAL|NUMERIC/.test(String(t || "").toUpperCase());
const fmtN = (n) => Number(n).toLocaleString();

const STARTER_OPTION = `{
  "tooltip": { "trigger": "axis" },
  "xAxis": { "type": "category" },
  "yAxis": {},
  "series": [{ "type": "bar" }]
}`;

const AGG_CHOICES = [
  ["none", "Raw"],
  ["sum", "Sum"],
  ["mean", "Mean"],
  ["count", "Count"],
  ["min", "Min"],
  ["max", "Max"],
  ["median", "Median"],
];

const EXTRA_WELLS = {
  size: ["Size", "number"],
  color: ["Colour", "any"],
  time: ["Play axis", "time"],
  shape: ["Shape", "category"],
  opacity: ["Opacity", "number"],
  facet_row: ["Small multiples · rows", "category"],
  facet_col: ["Small multiples · columns", "category"],
  tooltip: ["Tooltip", "any"],
  x: ["X axis", "any"],
  y: ["Y axis", "number"],
};

function prune(o) {
  if (Array.isArray(o)) return o;
  const out = {};
  for (const [k, v] of Object.entries(o)) {
    if (v === undefined || v === null || v === "") continue;
    if (v && typeof v === "object" && !Array.isArray(v)) {
      const p = prune(v);
      if (Object.keys(p).length) out[k] = p;
    } else out[k] = v;
  }
  return out;
}

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
}

function iconBtn(cls, label, text) {
  const b = el("button", cls, text);
  b.type = "button";
  b.setAttribute("aria-label", label);
  b.title = label;
  return b;
}

function loadLayout() {
  try {
    return { data: 236, viz: 324, dataCollapsed: false, vizCollapsed: false, gallery: true, ...JSON.parse(localStorage.getItem(LAYOUT_KEY) || "{}") };
  } catch (_) {
    return { data: 236, viz: 324, dataCollapsed: false, vizCollapsed: false, gallery: true };
  }
}

/** One floating tooltip for gallery tiles and suggestion chips (never clipped by a scroll box). */
let tipEl = null;
let tipTimer = null;
function showTip(target) {
  const text = target.dataset.tip;
  if (!text) return;
  clearTimeout(tipTimer);
  tipTimer = setTimeout(() => {
    if (!tipEl) {
      tipEl = el("div", "cbx-tip");
      tipEl.setAttribute("role", "tooltip");
      tipEl.id = "cbx-tip";
      document.body.appendChild(tipEl);
    }
    tipEl.textContent = "";
    const [head, ...rest] = text.split("\n");
    tipEl.append(el("b", "", head));
    if (rest.length) tipEl.append(el("span", "", rest.join(" ")));
    tipEl.hidden = false;
    const r = target.getBoundingClientRect();
    const w = tipEl.offsetWidth;
    const h = tipEl.offsetHeight;
    let left = r.left + r.width / 2 - w / 2;
    left = Math.max(8, Math.min(left, window.innerWidth - w - 8));
    let top = r.bottom + 8;
    if (top + h > window.innerHeight - 8) top = r.top - h - 8;
    tipEl.style.left = `${left}px`;
    tipEl.style.top = `${top}px`;
  }, 280);
}
function hideTip() {
  clearTimeout(tipTimer);
  if (tipEl) tipEl.hidden = true;
}
function withTip(node) {
  node.addEventListener("mouseenter", () => showTip(node));
  node.addEventListener("mouseleave", hideTip);
  node.addEventListener("focus", () => showTip(node));
  node.addEventListener("blur", hideTip);
  node.addEventListener("mousedown", hideTip);
  return node;
}

export class ChartBuilder {
  constructor({ onChartSaved }) {
    this.onChartSaved = onChartSaved;
    this.tables = [];
    this.views = [];
    this.columns = [];
    this.fields = [];
    this.visuals = [];
    this.selected = new Set();
    this.s = initialChartState();
    this.source = this.s.source;
    this.autoTitle = this.s.autoTitle;
    this.chartInst = null;
    this.lastOption = null;
    this.lastSpecOut = null;
    this.showMore = false;
    this.annotateMode = false;
    this.activeTab = "build";
    this.layout = loadLayout();
    this.collapsedSections = new Set();
    this._req = 0;
    this._mountTok = 0;
    this._kindsReq = 0;
    this._colCache = new Map();
    this._drag = null;
    this.animFrames = [];
    this.animPlaying = false;

    this._buildDom();
    this._debouncedPreview = debounce(() => this.updatePreview(), 150);
    this._bindStatic();
    this._applyLayout();
    this._renderMarkBtn();
    this._renderGallery();
    this._renderShelves();
    this._renderEmpty(PICK_MSG);
    this.loadVisuals();
    enhanceDashboardCards();
    window.addEventListener("kalq:chart-sql", (ev) => this.chartSql(ev.detail?.sql, ev.detail?.label));
    window.addEventListener("kalq:views-changed", () => this.refreshViews());
  }

  dispatch(action) {
    this.s = reduceChartState(this.s, action);
    this.source = this.s.source;
    this.autoTitle = this.s.autoTitle;
    return this.s;
  }

  _syncInputsFromState() {
    if (this.titleInput && this.titleInput.value !== this.s.title) {
      this.titleInput.value = this.s.title;
    }
    if (this.saveNameInput && this.saveNameInput.value !== this.s.saveName) {
      this.saveNameInput.value = this.s.saveName;
      this._validateSaveName();
    }
    if (this.maxMarksSel) {
      const nextVal = this.s.max_marks === null || this.s.max_marks === undefined ? "" : String(this.s.max_marks);
      if (this.maxMarksSel.value !== nextVal) this.maxMarksSel.value = nextVal;
    }
  }

  _invalidateSuggestions() {
    const sug = document.getElementById("chart-suggest");
    if (sug) {
      sug.innerHTML = "";
      sug.hidden = true;
    }
  }

  _updateSamplingBadge(meta, rows) {
    if (!this.samplingBadge || !this.showAllBtn) return;
    const text = formatSamplingBadge(meta, rows);
    if (text) {
      this.samplingBadge.textContent = text;
      this.samplingBadge.hidden = false;
      this.showAllBtn.hidden = this.s.max_marks === 0;
    } else {
      this.samplingBadge.textContent = "";
      this.samplingBadge.hidden = true;
      this.showAllBtn.hidden = true;
    }
  }

  // ------------------------------------------------------------------ DOM
  _buildDom() {
    const panel = document.getElementById("panel-charts");
    panel.innerHTML = `
      <div class="cbx" id="cbx-root">
        <aside class="cbx-pane cbx-data" id="cbx-data" aria-label="Data">
          <div class="cbx-pane-head">
            <h2 class="cbx-pane-title"><span class="cbx-pane-dot" aria-hidden="true"></span>Data</h2>
            <button type="button" class="cbx-icon-btn" id="cbx-data-toggle" aria-expanded="true" aria-controls="cbx-data-body" aria-label="Collapse the Data pane" title="Collapse the Data pane">&#8249;</button>
          </div>
          <div class="cbx-pane-body" id="cbx-data-body">
            <div class="cbx-field">
              <label class="cbx-label" for="cb-table-select">Source</label>
              <select id="cb-table-select" class="select"></select>
            </div>
            <div class="cbx-search">
              <input id="cb-field-search" type="search" class="input" placeholder="Search fields" aria-label="Search fields">
            </div>
            <div id="cb-field-pills" class="cbx-sections"></div>
            <p class="cbx-pane-foot">Drag a field onto a well, or double-click it to add it to the best one. Click to select fields for suggestions.</p>
          </div>
        </aside>
        <div class="cbx-resizer" id="cbx-resize-data" role="separator" tabindex="0" aria-orientation="vertical" aria-controls="cbx-data" aria-label="Resize the Data pane" aria-valuemin="180" aria-valuemax="380"></div>
        <main class="cbx-stage" aria-label="Chart canvas">
          <header class="cbx-stage-head">
            <div class="cbx-title-wrap">
              <input id="cb-title-input" type="text" class="cbx-title" placeholder="Untitled chart" aria-label="Chart title" spellcheck="false">
              <div id="cb-preview-status" class="cb-preview-status" role="status" aria-live="polite">${PICK_MSG}</div>
            </div>
            <div class="cbx-stage-actions" role="toolbar" aria-label="Chart actions">
              <button type="button" id="cb-export-btn" class="btn btn-ghost btn-sm" aria-haspopup="dialog" aria-expanded="false">Export</button>
              <div class="cbx-save-group">
                <input id="cb-save-name" type="text" class="input input-sm" placeholder="save_as_name" aria-label="Save chart name" aria-describedby="cb-save-hint" spellcheck="false">
                <button type="button" class="btn btn-primary btn-sm" id="cb-save-btn">Save chart</button>
              </div>
            </div>
          </header>
          <div id="cb-save-hint" class="cbx-save-hint" role="status" aria-live="polite"></div>
          <div class="cb-canvas-card">
            <div class="cb-status-row">
              <span id="cb-mark-chip" class="cbx-mark-chip"></span>
              <div class="cb-sampling-controls">
                <span id="cb-sampling-badge" class="cb-sampling-badge" role="status" aria-live="polite" hidden></span>
                <button type="button" id="cb-show-all-btn" class="btn btn-ghost btn-sm cb-show-all-btn" hidden>Show all</button>
              </div>
            </div>
            <div id="cb-calc-warn" class="cb-calc-warn"></div>
            <div id="cb-geo-notice" class="cbx-notice" role="status" aria-live="polite" hidden></div>
            <div id="cb-anim-controls" class="cb-anim-controls" role="group" aria-label="Animation playback" hidden>
              <button type="button" class="btn btn-ghost btn-sm" id="cb-anim-prev" aria-label="Previous frame">&#9664;</button>
              <button type="button" class="btn btn-secondary btn-sm" id="cb-anim-play" aria-label="Pause animation" aria-pressed="true">Pause</button>
              <button type="button" class="btn btn-ghost btn-sm" id="cb-anim-next" aria-label="Next frame">&#9654;</button>
              <input type="range" id="cb-anim-scrub" min="0" max="0" step="1" value="0" aria-label="Animation frame">
              <span id="cb-anim-label" class="cb-anim-label" aria-live="polite"></span>
            </div>
            <div class="cbx-canvas-wrap">
              <div id="cb-chart-canvas" class="cb-chart-canvas" role="img" aria-label="Live chart preview"></div>
              <div id="cb-empty" class="cbx-empty" aria-live="polite"></div>
            </div>
            <div id="cb-source-note" class="cbx-source-note muted" hidden></div>
            <div id="cb-chart-data"></div>
          </div>
        </main>
        <div class="cbx-resizer" id="cbx-resize-viz" role="separator" tabindex="0" aria-orientation="vertical" aria-controls="cbx-viz" aria-label="Resize the Visualize pane" aria-valuemin="280" aria-valuemax="480"></div>
        <aside class="cbx-pane cbx-viz" id="cbx-viz" aria-label="Visualize">
          <div class="cbx-pane-head">
            <button type="button" class="cbx-icon-btn" id="cbx-viz-toggle" aria-expanded="true" aria-controls="cbx-viz-body" aria-label="Collapse the Visualize pane" title="Collapse the Visualize pane">&#8250;</button>
            <h2 class="cbx-pane-title"><span class="cbx-pane-dot is-accent" aria-hidden="true"></span>Visualize</h2>
          </div>
          <div class="cbx-viz-body" id="cbx-viz-body">
            <div class="cbx-tabs" role="tablist" aria-label="Visualize">
              <button type="button" role="tab" class="cbx-tab" id="cb-tab-build" data-tab="build" aria-selected="true" aria-controls="cb-tabpanel-build">Build</button>
              <button type="button" role="tab" class="cbx-tab" id="cb-tab-format" data-tab="format" aria-selected="false" aria-controls="cb-tabpanel-format" tabindex="-1">Format</button>
              <button type="button" role="tab" class="cbx-tab" id="cb-tab-story" data-tab="story" aria-selected="false" aria-controls="cb-tabpanel-story" tabindex="-1">Story</button>
            </div>
            <div class="cbx-pane-body cbx-tabpanels">
              <section role="tabpanel" id="cb-tabpanel-build" class="cbx-tabpanel" aria-labelledby="cb-tab-build">
                <div id="cb-suggest-strip" class="cbx-suggest" aria-label="Suggested visuals"></div>
                <div class="cbx-gallery">
                  <button type="button" id="cb-mark-btn" class="cbx-gallery-head" aria-expanded="true" aria-controls="cb-gallery"></button>
                  <div id="cb-gallery" class="cbx-gallery-body">
                    <input id="cb-visual-search" type="search" class="input input-sm" placeholder="Search visual types" aria-label="Search visual types">
                    <div id="cb-gallery-groups" class="cbx-gallery-groups"></div>
                  </div>
                </div>
                <div class="cbx-wells-head">
                  <h3 class="cbx-section-title">Fields</h3>
                  <span id="cb-visual-actions" class="cbx-visual-actions"></span>
                  <button type="button" class="btn btn-link" id="cb-clear-btn" title="Remove every field, the title and the story text">Clear</button>
                </div>
                <div id="cb-shelves" class="cb-shelves cbx-wells" aria-label="Field wells"></div>
                <div id="cb-time-warning" class="cb-time-warning" role="alert" hidden></div>
                <div id="cb-hint" class="cbx-hint"></div>
                <div id="cb-custom" class="cbx-custom" hidden>
                  <label class="cbx-label" for="cb-custom-editor">ECharts option (JSON)</label>
                  <textarea id="cb-custom-editor" class="cbx-code" spellcheck="false" rows="14" aria-describedby="cb-custom-error"></textarea>
                  <div id="cb-custom-error" class="cbx-code-error" role="alert" hidden></div>
                  <div id="cb-custom-cols" class="cbx-hint"></div>
                </div>
              </section>
              <section role="tabpanel" id="cb-tabpanel-format" class="cbx-tabpanel cbx-form" aria-labelledby="cb-tab-format" hidden></section>
              <section role="tabpanel" id="cb-tabpanel-story" class="cbx-tabpanel cbx-form" aria-labelledby="cb-tab-story" hidden></section>
            </div>
          </div>
        </aside>
      </div>`;
    const $ = (id) => document.getElementById(id);
    this.panel = panel;
    this.root = $("cbx-root");
    this.tableSel = $("cb-table-select");
    this.pillsEl = $("cb-field-pills");
    this.searchEl = $("cb-field-search");
    this.shelvesEl = $("cb-shelves");
    this.markBtn = $("cb-mark-btn");
    this.galleryEl = $("cb-gallery");
    this.galleryGroups = $("cb-gallery-groups");
    this.visualSearch = $("cb-visual-search");
    this.suggestEl = $("cb-suggest-strip");
    this.visualActions = $("cb-visual-actions");
    this.titleInput = $("cb-title-input");
    this.exportBtn = $("cb-export-btn");
    this.saveNameInput = $("cb-save-name");
    this.saveBtn = $("cb-save-btn");
    this.saveHint = $("cb-save-hint");
    this.clearBtn = $("cb-clear-btn");
    this.statusEl = $("cb-preview-status");
    this.markChip = $("cb-mark-chip");
    this.samplingBadge = $("cb-sampling-badge");
    this.showAllBtn = $("cb-show-all-btn");
    // lives in the Format tab (moved in on render); kept as one element so its state survives
    this.maxMarksSel = el("select", "select select-sm cb-max-marks");
    this.maxMarksSel.id = "cb-max-marks";
    this.maxMarksSel.setAttribute("aria-label", "Maximum marks to plot");
    for (const [v, t] of [["", "Auto (50k 2D / 5k 3D)"], ["1000", "1,000"], ["5000", "5,000"], ["10000", "10,000"], ["25000", "25,000"], ["0", "All rows"]]) {
      const o = document.createElement("option");
      o.value = v;
      o.textContent = t;
      this.maxMarksSel.appendChild(o);
    }
    this.canvasEl = $("cb-chart-canvas");
    this.emptyEl = $("cb-empty");
    this.geoNotice = $("cb-geo-notice");
    this.calcWarn = $("cb-calc-warn");
    this.dataEl = $("cb-chart-data");
    this.timeWarnEl = $("cb-time-warning");
    this.hintEl = $("cb-hint");
    this.animEl = $("cb-anim-controls");
    this.customEl = $("cb-custom");
    this.customEditor = $("cb-custom-editor");
    this.customError = $("cb-custom-error");
    this.customCols = $("cb-custom-cols");
    this.noteEl = $("cb-source-note");
    this.tabs = [...panel.querySelectorAll(".cbx-tab")];
  }

  _bindStatic() {
    this.tableSel.addEventListener("change", () => this._onSourceChange());
    this.searchEl.addEventListener("input", () => this._renderFieldPills());
    this.visualSearch.addEventListener("input", () => this._renderGallery());
    this.titleInput.addEventListener("input", () => {
      this.dispatch({ type: "SET_TITLE", title: this.titleInput.value });
      if (!this.saveNameInput.value.trim()) {
        this.saveNameInput.placeholder = slugifyChartName(this.titleInput.value) || "save_as_name";
      }
      this._debouncedPreview();
    });
    this.titleInput.addEventListener("keydown", (ev) => {
      if (ev.key === "Enter") this.titleInput.blur();
    });
    this.saveBtn.addEventListener("click", () => this.saveChart());
    this.saveNameInput.addEventListener("input", () => {
      this.dispatch({ type: "SET_SAVE_NAME", saveName: this.saveNameInput.value });
      this._validateSaveName();
    });
    this.saveNameInput.addEventListener("keydown", (ev) => {
      if (ev.key === "Enter") this.saveChart();
    });
    this.clearBtn.addEventListener("click", () => {
      this.dispatch({ type: "CLEAR" });
      this.selected.clear();
      this._syncInputsFromState();
      this._warnTime("");
      this._updateSamplingBadge(null);
      this._renderShelves();
      this._renderFieldPills();
      this._clearCanvas(this.isCustom ? CUSTOM_MSG : PICK_MSG);
    });
    this.maxMarksSel.addEventListener("change", () => {
      const val = this.maxMarksSel.value === "" ? null : Number(this.maxMarksSel.value);
      this.dispatch({ type: "SET_MAX_MARKS", maxMarks: val });
      if (this._canPreview()) this._debouncedPreview();
    });
    this.showAllBtn.addEventListener("click", () => {
      this.dispatch({ type: "SET_MAX_MARKS", maxMarks: 0 });
      this._syncInputsFromState();
      if (this._canPreview()) this.updatePreview();
    });
    this.markBtn.addEventListener("click", () => this._setGalleryOpen(!this.layout.gallery));
    this.exportBtn.addEventListener("click", () =>
      openPopover(this.exportBtn, (box, close) => exportPanel(box, this, close), { label: "Export", align: "right" })
    );
    for (const t of this.tabs) {
      t.addEventListener("click", () => this.showTab(t.dataset.tab));
      t.addEventListener("keydown", (ev) => {
        const i = this.tabs.indexOf(t);
        let j = null;
        if (ev.key === "ArrowRight") j = (i + 1) % this.tabs.length;
        else if (ev.key === "ArrowLeft") j = (i - 1 + this.tabs.length) % this.tabs.length;
        else if (ev.key === "Home") j = 0;
        else if (ev.key === "End") j = this.tabs.length - 1;
        if (j === null) return;
        ev.preventDefault();
        this.showTab(this.tabs[j].dataset.tab);
        this.tabs[j].focus();
      });
    }
    this.customEditor.addEventListener("input", () => {
      this.s.raw_text = this.customEditor.value;
      if (this._validateCustom()) this._debouncedPreview();
    });
    this.customEditor.addEventListener("keydown", (ev) => {
      if (ev.key === "Tab" && !ev.shiftKey) {
        ev.preventDefault();
        const t = this.customEditor;
        t.setRangeText("  ", t.selectionStart, t.selectionEnd, "end");
        t.dispatchEvent(new Event("input"));
      }
    });
    document.getElementById("cbx-data-toggle").addEventListener("click", () => this._togglePane("data"));
    document.getElementById("cbx-viz-toggle").addEventListener("click", () => this._togglePane("viz"));
    this._bindResizer("data");
    this._bindResizer("viz");
    // drags that end anywhere (drop outside a well, Escape) must clear the well highlights
    document.addEventListener("dragend", () => this._endDrag());
    if (typeof ResizeObserver !== "undefined") {
      new ResizeObserver(() => this.chartInst && this.chartInst.resize()).observe(this.canvasEl);
    }
    this._bindAnim();
  }

  // ------------------------------------------------------------------ layout: panes, resizers, tabs
  _applyLayout() {
    const L = this.layout;
    this.root.style.setProperty("--cbx-data-w", `${L.dataCollapsed ? 44 : L.data}px`);
    this.root.style.setProperty("--cbx-viz-w", `${L.vizCollapsed ? 44 : L.viz}px`);
    this.root.classList.toggle("data-collapsed", !!L.dataCollapsed);
    this.root.classList.toggle("viz-collapsed", !!L.vizCollapsed);
    const dt = document.getElementById("cbx-data-toggle");
    const vt = document.getElementById("cbx-viz-toggle");
    dt.setAttribute("aria-expanded", String(!L.dataCollapsed));
    dt.innerHTML = L.dataCollapsed ? "&#8250;" : "&#8249;";
    dt.title = L.dataCollapsed ? "Expand the Data pane" : "Collapse the Data pane";
    dt.setAttribute("aria-label", dt.title);
    vt.setAttribute("aria-expanded", String(!L.vizCollapsed));
    vt.innerHTML = L.vizCollapsed ? "&#8249;" : "&#8250;";
    vt.title = L.vizCollapsed ? "Expand the Visualize pane" : "Collapse the Visualize pane";
    vt.setAttribute("aria-label", vt.title);
    document.getElementById("cbx-resize-data").setAttribute("aria-valuenow", String(L.data));
    document.getElementById("cbx-resize-viz").setAttribute("aria-valuenow", String(L.viz));
    this.markBtn.setAttribute("aria-expanded", String(!!L.gallery));
    this.galleryEl.hidden = !L.gallery;
    requestAnimationFrame(() => this.chartInst?.resize());
  }

  _saveLayout() {
    try {
      localStorage.setItem(LAYOUT_KEY, JSON.stringify(this.layout));
    } catch (_) {}
  }

  _togglePane(which) {
    const k = which === "data" ? "dataCollapsed" : "vizCollapsed";
    this.layout[k] = !this.layout[k];
    this._applyLayout();
    this._saveLayout();
  }

  _bindResizer(which) {
    const handle = document.getElementById(`cbx-resize-${which}`);
    const [min, max] = which === "data" ? [180, 380] : [280, 480];
    const set = (w) => {
      this.layout[which] = Math.round(Math.max(min, Math.min(max, w)));
      this.layout[which === "data" ? "dataCollapsed" : "vizCollapsed"] = false;
      this._applyLayout();
    };
    handle.addEventListener("pointerdown", (ev) => {
      ev.preventDefault();
      handle.setPointerCapture(ev.pointerId);
      const startX = ev.clientX;
      const start = this.layout[which];
      this.root.classList.add("is-resizing");
      const move = (e) => set(which === "data" ? start + (e.clientX - startX) : start - (e.clientX - startX));
      const up = () => {
        handle.removeEventListener("pointermove", move);
        handle.removeEventListener("pointerup", up);
        this.root.classList.remove("is-resizing");
        this._saveLayout();
      };
      handle.addEventListener("pointermove", move);
      handle.addEventListener("pointerup", up);
    });
    handle.addEventListener("dblclick", () => this._togglePane(which));
    handle.addEventListener("keydown", (ev) => {
      const step = ev.shiftKey ? 48 : 16;
      const grow = which === "data" ? 1 : -1;
      if (ev.key === "ArrowRight") set(this.layout[which] + step * grow);
      else if (ev.key === "ArrowLeft") set(this.layout[which] - step * grow);
      else if (ev.key === "Enter") this._togglePane(which);
      else return;
      ev.preventDefault();
      this._saveLayout();
    });
  }

  showTab(tab) {
    this.activeTab = tab;
    for (const t of this.tabs) {
      const on = t.dataset.tab === tab;
      t.setAttribute("aria-selected", String(on));
      t.tabIndex = on ? 0 : -1;
      document.getElementById(t.getAttribute("aria-controls")).hidden = !on;
    }
    if (this.layout.vizCollapsed) this._togglePane("viz");
    closePopover();
    this._renderTabPanel();
  }

  _renderTabPanel() {
    if (this.activeTab === "format") {
      const box = document.getElementById("cb-tabpanel-format");
      box.textContent = "";
      stylePanel(box, this);
      box.appendChild(section("Data"));
      box.appendChild(row("Max marks", this.maxMarksSel, "Large tables are sampled to this many points; aggregated charts are not affected"));
    } else if (this.activeTab === "story") {
      const box = document.getElementById("cb-tabpanel-story");
      box.textContent = "";
      storyPanel(box, this);
    }
  }

  _setGalleryOpen(open) {
    this.layout.gallery = open;
    this._applyLayout();
    this._saveLayout();
    if (open) this.galleryEl.querySelector('.mark-opt[tabindex="0"]')?.focus({ preventScroll: true });
  }

  // ------------------------------------------------------------------ sources
  async setTables(tables, preferredTable) {
    this.tables = tables;
    await this._loadViews();
    this._renderSourceSelect();
    const names = [...tables.map((t) => t.name), ...this.views.map((v) => v.name)];
    const target = preferredTable && names.includes(preferredTable) ? preferredTable : names[0] || "";
    if (target) {
      this.tableSel.value = target;
      await this.selectTable(target, target !== this.source.name);
    } else {
      this._renderEmpty();
    }
  }

  async _loadViews() {
    try {
      this.views = await apiFetch("/api/views");
    } catch (_) {
      this.views = [];
    }
  }

  async refreshViews() {
    await this._loadViews();
    const cur = this.tableSel.value;
    this._renderSourceSelect();
    if (cur) this.tableSel.value = cur;
  }

  _renderSourceSelect() {
    const sel = this.tableSel;
    sel.innerHTML = "";
    const group = (label, items) => {
      if (!items.length) return;
      const g = document.createElement("optgroup");
      g.label = label;
      for (const name of items) {
        const o = document.createElement("option");
        o.value = name;
        o.textContent = name;
        g.appendChild(o);
      }
      sel.appendChild(g);
    };
    group("Tables", this.tables.map((t) => t.name));
    group("Saved views", this.views.map((v) => v.name));
    if (this.source.kind === "sql") {
      const g = document.createElement("optgroup");
      g.label = "Query result";
      const o = document.createElement("option");
      o.value = "__sql__";
      o.textContent = this.source.label || "Notebook result";
      g.appendChild(o);
      sel.appendChild(g);
      sel.value = "__sql__";
    } else if (this.source.name) {
      sel.value = this.source.name;
    }
  }

  _sourceBody() {
    return this.source.kind === "sql" ? { sql: this.source.sql } : { table: this.source.name };
  }

  get table() {
    return this.source.kind === "sql" ? "" : this.source.name;
  }

  async _onSourceChange() {
    const v = this.tableSel.value;
    if (v === "__sql__") return;
    await this.selectTable(v, true);
  }

  async selectTable(name, clearShelves = false) {
    this._stopAnim();
    const srcChanged = clearShelves || this.source.kind !== "table" || this.source.name !== name;
    if (srcChanged) {
      this._invalidateSuggestions();
      this.dispatch({ type: "SET_SOURCE", source: { kind: "table", name } });
      this.selected.clear();
      this._syncInputsFromState();
      this._warnTime("");
      this._updateSamplingBadge(null);
    } else {
      this.source = { kind: "table", name };
      this.s = { ...this.s, source: this.source };
    }
    const ver = this.s.suggestionsVersion;
    this._renderSourceSelect();
    try {
      const desc = await apiFetch(`/api/tables/${encodeURIComponent(name)}/describe`);
      if (ver !== this.s.suggestionsVersion) return;
      this.columns = desc.columns || [];
    } catch (_) {
      if (ver !== this.s.suggestionsVersion) return;
      this.columns = [];
    }
    this._afterColumns();
  }

  /** Chart a notebook SQL result without saving a view first. */
  async chartSql(sql, label) {
    if (!sql) return;
    this._stopAnim();
    try {
      const res = await apiFetch("/api/query", { method: "POST", body: JSON.stringify({ sql, limit: 1 }) });
      this.columns = (res.columns || []).map((c) => (typeof c === "string" ? { name: c, type: "VARCHAR" } : c));
    } catch (err) {
      toast(err.message, "error");
      return;
    }
    this._invalidateSuggestions();
    this.dispatch({ type: "SET_SOURCE", source: { kind: "sql", sql, label: label || "Notebook result" } });
    this.selected.clear();
    this._syncInputsFromState();
    this._warnTime("");
    this._updateSamplingBadge(null);
    this._renderSourceSelect();
    this._afterColumns();
    document.getElementById("tab-charts")?.click();
  }

  _afterColumns() {
    this.fields = fieldInfos(this.columns, null);
    this._loadKinds();
    this._renderFieldPills();
    this._renderShelves();
    this._renderCustomCols();
    if (this._canPreview()) this._debouncedPreview();
    else this._clearCanvas(this.isCustom ? CUSTOM_MSG : PICK_MSG);
  }

  /** Ask the server what each field is; fall back to the type/name inference already applied. */
  async _loadKinds() {
    const req = ++this._kindsReq;
    if (!this.columns.length) return;
    try {
      const kinds = await apiFetch("/api/fields/kinds", { method: "POST", body: JSON.stringify(this._sourceBody()) });
      if (req !== this._kindsReq || !Array.isArray(kinds)) return;
      this.fields = fieldInfos(this.columns, kinds);
      this._renderFieldPills();
      this._renderShelves();
    } catch (_) {
      /* endpoint missing or failed: the inferred kinds stay */
    }
  }

  fieldInfo(name) {
    return this.fields.find((f) => f.name === name) || null;
  }

  // ------------------------------------------------------------------ custom visual types
  async loadVisuals() {
    try {
      const list = await apiFetch("/api/visuals");
      this.visuals = Array.isArray(list) ? list.filter((v) => v && v.name) : [];
    } catch (_) {
      this.visuals = [];
    }
    this._renderGallery();
    if (this.s.visual) {
      this._renderMarkBtn();
      this._renderShelves();
    }
  }

  get visualDef() {
    return this.s.visual ? this.visuals.find((v) => v.name === this.s.visual) || null : null;
  }

  setVisual(name) {
    if (this.s.visual === name && this.s.mark === "custom") return;
    this._stopAnim();
    const def = this.visuals.find((v) => v.name === name);
    // carry over fields already placed when they fit the new slots
    const slots = {};
    if (def?.slots) {
      const placed = this._assignedFields();
      for (const sl of def.slots) {
        const hit = placed.find((f) => compat(this.fieldInfo(f)?.kind || "category", sl.kind || "any") === "ok" && !Object.values(slots).some((v) => v.field === f));
        if (hit) slots[sl.id] = { field: hit, ...(sl.aggregate ? { aggregate: sl.aggregate } : {}) };
      }
    }
    this.dispatch({ type: "SET_VISUAL", visual: name, slots });
    this._afterMarkChange();
  }

  openVisualEditor(mode, def) {
    openVisualEditor({
      mode,
      def,
      builder: this,
      onSaved: async (saved) => {
        await this.loadVisuals();
        if (saved?.name) this.setVisual(saved.name);
      },
      onDeleted: async (name) => {
        if (this.s.visual === name) this.setMark("bar");
        await this.loadVisuals();
      },
    });
  }

  // ------------------------------------------------------------------ gallery
  _renderMarkBtn() {
    const def = this.visualDef;
    const m = MARKS[this.s.mark] || MARKS.bar;
    const label = this.s.visual ? def?.label || this.s.visual : m.label;
    this.markBtn.textContent = "";
    const ic = el("span", "cbx-gallery-icon");
    if (this.s.visual) ic.append(this._visualIcon(def));
    else ic.innerHTML = m.icon;
    const text = el("span", "cbx-gallery-text");
    text.append(el("small", "", "Visual type"), el("b", "cbx-mark-name", label));
    const caret = el("span", "cbx-caret", "▾");
    caret.setAttribute("aria-hidden", "true");
    this.markBtn.append(ic, text, caret);
    this.markBtn.setAttribute("aria-label", `Visual type: ${label}. ${this.layout.gallery ? "Hide" : "Show"} the gallery`);
    this.markChip.textContent = label;
    this.markChip.hidden = false;
  }

  _visualIcon(def) {
    const src = visualIconSrc(def?.icon);
    if (src) {
      const img = document.createElement("img");
      img.src = src;
      img.alt = "";
      img.width = 22;
      img.height = 22;
      return img;
    }
    const span = el("span", "cbx-svg");
    span.innerHTML = MARK_ICONS.visual; // trusted constant
    return span;
  }

  _galleryEntries() {
    const groups = MARK_GROUPS.map((g) => ({
      label: g.label,
      items: g.marks.map(([id]) => ({ kind: "mark", id, label: MARKS[id].label, desc: MARKS[id].desc })),
    }));
    const custom = groups.find((g) => g.label === "Custom");
    const known = new Set(groups.map((g) => g.label));
    for (const v of this.visuals) {
      const item = { kind: "visual", id: v.name, label: v.label || v.name, desc: v.description || "", def: v };
      const g = v.group && known.has(v.group) && v.group !== "Custom" ? groups.find((x) => x.label === v.group) : custom;
      g.items.push(item);
    }
    custom.items.push({ kind: "new", id: "__new__", label: "New visual type", desc: "Define your own visual: slots for fields plus an ECharts template." });
    return groups;
  }

  _renderGallery() {
    const q = this.visualSearch.value.trim().toLowerCase();
    const host = this.galleryGroups;
    host.textContent = "";
    let any = false;
    for (const g of this._galleryEntries()) {
      const items = g.items.filter((it) => !q || `${it.label} ${it.desc} ${g.label}`.toLowerCase().includes(q));
      if (!items.length) continue;
      any = true;
      const sec = el("div", "cbx-ggroup");
      const h = el("div", "cbx-ggroup-label", g.label);
      h.id = `cbx-g-${g.label.replace(/\W+/g, "-").toLowerCase()}`;
      const grid = el("div", "mark-grid");
      grid.setAttribute("role", "group");
      grid.setAttribute("aria-labelledby", h.id);
      for (const it of items) grid.appendChild(this._galleryTile(it));
      sec.append(h, grid);
      host.appendChild(sec);
    }
    if (!any) host.append(el("div", "cbx-gallery-empty", `No visual type matches "${this.visualSearch.value.trim()}".`));
    // roving tabindex: one tab stop for the whole grid, arrow keys move between tiles
    const tiles = [...host.querySelectorAll(".mark-opt")];
    const active = tiles.find((t) => t.classList.contains("active")) || tiles[0];
    tiles.forEach((t) => (t.tabIndex = t === active ? 0 : -1));
  }

  _galleryTile(it) {
    const b = el("button", "mark-opt");
    b.type = "button";
    const active =
      it.kind === "mark" ? !this.s.visual && this.s.mark === it.id : it.kind === "visual" ? this.s.visual === it.id : false;
    if (active) b.classList.add("active");
    if (it.kind === "mark") {
      b.dataset.mark = it.id;
      b.innerHTML = MARKS[it.id].icon; // trusted constant
    } else if (it.kind === "visual") {
      b.dataset.visual = it.id;
      b.append(this._visualIcon(it.def));
      if (it.def?.builtin === false) b.classList.add("is-project");
    } else {
      b.id = "cb-new-visual";
      b.classList.add("is-new");
      b.innerHTML = MARK_ICONS.plus;
    }
    b.setAttribute("aria-pressed", String(active));
    b.setAttribute("aria-label", it.label);
    if (it.desc) b.setAttribute("aria-description", it.desc);
    b.dataset.tip = it.desc ? `${it.label}\n${it.desc}` : it.label;
    withTip(b);
    b.addEventListener("click", () => {
      hideTip();
      if (it.kind === "mark") this.setMark(it.id);
      else if (it.kind === "visual") this.setVisual(it.id);
      else this.openVisualEditor("new");
    });
    b.addEventListener("keydown", (ev) => this._galleryKey(ev, b));
    return b;
  }

  _galleryKey(ev, b) {
    const tiles = [...this.galleryGroups.querySelectorAll(".mark-opt")];
    const i = tiles.indexOf(b);
    const grid = b.parentElement;
    const cols = Math.max(1, getComputedStyle(grid).gridTemplateColumns.split(" ").length);
    let j = null;
    if (ev.key === "ArrowRight") j = i + 1;
    else if (ev.key === "ArrowLeft") j = i - 1;
    else if (ev.key === "ArrowDown") j = i + cols;
    else if (ev.key === "ArrowUp") j = i - cols;
    else if (ev.key === "Home") j = 0;
    else if (ev.key === "End") j = tiles.length - 1;
    if (j === null) return;
    ev.preventDefault();
    j = Math.max(0, Math.min(tiles.length - 1, j));
    tiles.forEach((t) => (t.tabIndex = -1));
    tiles[j].tabIndex = 0;
    tiles[j].focus();
  }

  setMark(id) {
    if (this.s.mark === id && !this.s.visual) return;
    this._stopAnim();
    this._remapFor(id);
    this.dispatch({ type: "SET_MARK", mark: id });
    if (id === "custom" && !this.s.raw_text.trim()) this.s.raw_text = STARTER_OPTION;
    this._afterMarkChange();
  }

  _afterMarkChange() {
    this._renderMarkBtn();
    this._renderGallery();
    this._renderShelves();
    this._renderCustomPane();
    if (this.activeTab === "format") this._renderTabPanel();
    if (this._canPreview()) this._debouncedPreview();
    else this._clearCanvas(this.isCustom ? CUSTOM_MSG : PICK_MSG);
  }

  /** Move already-placed fields into the new mark's empty required wells when they fit (x -> geo etc). */
  _remapFor(mark) {
    const wells = wellsFor(mark).wells;
    const keep = channelsFor(mark);
    const loose = SINGLE.filter((ch) => this.s.enc[ch]?.field && !keep.has(ch)).map((ch) => [ch, this.s.enc[ch].field]);
    for (const w of wells) {
      if (!w.required || w.id === "tooltip" || this.s.enc[w.id]?.field) continue;
      const idx = loose.findIndex(([, f]) => compat(this.fieldInfo(f)?.kind || "category", w.kind) === "ok");
      if (idx < 0) continue;
      const [from, f] = loose.splice(idx, 1)[0];
      this.dispatch({ type: "SET_CHANNEL", channel: from, field: null });
      this.dispatch({ type: "SET_CHANNEL", channel: w.id, field: f });
    }
  }

  get isCustom() {
    return this.s.mark === "custom" && !this.s.visual;
  }

  _renderCustomPane() {
    this.customEl.hidden = !this.isCustom;
    this.shelvesEl.hidden = this.isCustom;
    if (this.isCustom) {
      if (this.customEditor.value !== this.s.raw_text) this.customEditor.value = this.s.raw_text;
      this._validateCustom();
      this._renderCustomCols();
    }
    const def = this.visualDef;
    this.hintEl.textContent = this.s.visual ? def?.description || "" : chartHintText(this.s);
    this.hintEl.hidden = !this.hintEl.textContent;
    this._renderVisualActions();
  }

  _renderVisualActions() {
    const host = this.visualActions;
    host.textContent = "";
    if (!this.s.visual) return;
    const def = this.visualDef;
    const builtin = def?.builtin !== false;
    const b = el("button", "btn btn-link", builtin ? "Duplicate as new type" : "Edit visual type");
    b.type = "button";
    b.id = "cb-edit-visual";
    b.addEventListener("click", () => this.openVisualEditor(builtin ? "duplicate" : "edit", def));
    host.append(b);
  }

  _renderCustomCols() {
    if (!this.customCols) return;
    this.customCols.textContent = this.columns.length
      ? `Data is injected as dataset.source (header row first). Columns: ${this.columns.map((c) => c.name).join(", ")}`
      : "";
  }

  /** Parse the editor; show a line/column message on error. Returns the parsed object or null. */
  _parseCustom() {
    try {
      const v = JSON.parse(this.s.raw_text);
      if (!v || typeof v !== "object" || Array.isArray(v)) throw new Error("The option must be a JSON object");
      return { value: v };
    } catch (err) {
      let msg = err.message;
      const m = /position (\d+)/.exec(msg);
      if (m) {
        const upto = this.s.raw_text.slice(0, Number(m[1]));
        const line = upto.split("\n").length;
        const col = upto.length - upto.lastIndexOf("\n");
        msg = `Line ${line}, column ${col}: ${msg.replace(/ in JSON at position \d+.*/, "").replace(/\s*\(line.*\)/, "")}`;
      }
      return { error: msg };
    }
  }

  _validateCustom() {
    const r = this._parseCustom();
    this.customError.hidden = !r.error;
    this.customError.textContent = r.error ? `Invalid JSON. ${r.error}` : "";
    this.customEditor.setAttribute("aria-invalid", r.error ? "true" : "false");
    return !r.error;
  }

  // ------------------------------------------------------------------ wells
  /** Time shelf rule: timestamp, date, year-like integer, or any whole-number column (probed). */
  async _timeOk(field) {
    const col = this.columns.find((c) => c.name === field);
    if (!col) return { ok: false, msg: `"${field}" is not a field of this source.` };
    if (isTimeCompatible(col)) return { ok: true, col };
    if (isNumType(col.type)) {
      try {
        const p = await apiFetch("/api/chart/probe", {
          method: "POST",
          body: JSON.stringify({ ...this._sourceBody(), field }),
        });
        if (p.whole_number && p.distinct <= 500) return { ok: true, col };
        if (p.whole_number) {
          return { ok: false, msg: `"${field}" has ${fmtN(p.distinct)} distinct values; the Time shelf animates up to 500 frames. Bucket it first (for example a year or decade).` };
        }
      } catch (_) {}
    }
    return {
      ok: false,
      msg: `"${field}" (${shortType(col.type)}) can't drive animation. The Time shelf takes a date, timestamp, or whole-number field such as year or period.`,
    };
  }

  async assignShelf(channel, field) {
    if (channel.startsWith("slot:")) return this.assignSlot(channel.slice(5), field);
    if (channel === "tooltip") {
      this.dispatch({ type: "SET_CHANNEL", channel: "tooltip", field });
      this._renderShelves();
      this._debouncedPreview();
      return;
    }
    if (channel === "time" && field) {
      const r = await this._timeOk(field);
      if (!r.ok) {
        this._warnTime(r.msg);
        this.dispatch({ type: "SET_CHANNEL", channel: "time", field: null });
        this._renderShelves();
        return;
      }
      this._warnTime("");
      this.dispatch({
        type: "SET_CHANNEL",
        channel: "time",
        field,
        timeunit: isDateType(r.col) ? "year" : undefined,
      });
    } else if (channel === "time") {
      this._warnTime("");
      this.dispatch({ type: "SET_CHANNEL", channel: "time", field: null });
    } else {
      this.dispatch({ type: "SET_CHANNEL", channel, field: field || null });
    }
    this._focusCh = channel;
    this._renderShelves();
    this._debouncedPreview();
  }

  assignSlot(slot, field) {
    const sl = this.visualDef?.slots?.find((x) => x.id === slot);
    this.dispatch({ type: "SET_SLOT", slot, field, aggregate: field && !this.s.slots[slot] ? sl?.aggregate : undefined });
    this._focusCh = `slot:${slot}`;
    this._renderShelves();
    if (this._canPreview()) this._debouncedPreview();
    else this._clearCanvas(PICK_MSG);
  }

  _warnTime(msg) {
    this.timeWarnEl.textContent = msg;
    this.timeWarnEl.hidden = !msg;
  }

  /** The wells the current visual shows: `{ wells, hiddenCount }`. */
  _wellDefs() {
    if (this.s.visual) {
      const def = this.visualDef;
      const slots = def?.slots?.length
        ? def.slots
        : Object.keys(this.s.slots).map((id) => ({ id, label: id, kind: "any" }));
      return {
        wells: slots.map((sl) => ({
          id: `slot:${sl.id}`,
          slot: sl.id,
          label: sl.label || sl.id,
          kind: KIND_LABELS[sl.kind] ? sl.kind : "any",
          required: !!sl.required,
          aggregate: sl.aggregate,
        })),
        hiddenCount: 0,
      };
    }
    if (this.isCustom) return { wells: [], hiddenCount: 0 };
    const spec = wellsFor(this.s.mark);
    const out = spec.wells.map((w) => ({ ...w, multi: w.id === "tooltip" }));
    if (MARKS_MULTI.has(this.s.mark)) out.forEach((w) => w.id === "tooltip" && (w.label = "Dimensions"));
    let hidden = 0;
    for (const id of spec.extra) {
      const assigned = id === "tooltip" ? this.s.tooltip.length > 0 : !!this.s.enc[id]?.field;
      if (!this.showMore && !assigned) {
        hidden += 1;
        continue;
      }
      const [label, kind] = EXTRA_WELLS[id] || [CHANNEL_DEFS.find((c) => c.id === id)?.label || id, "any"];
      out.push({ id, label, kind, required: false, multi: id === "tooltip", extra: true });
    }
    return { wells: out, hiddenCount: hidden, extraCount: spec.extra.length };
  }

  _isFilled(id) {
    if (id.startsWith("slot:")) return !!this.s.slots[id.slice(5)]?.field;
    if (id === "tooltip") return this.s.tooltip.length > 0;
    return !!this.s.enc[id]?.field;
  }

  _renderShelves() {
    this._renderCustomPane();
    const host = this.shelvesEl;
    host.innerHTML = "";
    const { wells, hiddenCount, extraCount } = this._wellDefs();
    for (const w of wells) host.appendChild(this._well(w));
    if (extraCount) {
      const more = el("button", "btn btn-ghost btn-sm cbx-more", this.showMore ? "Fewer fields" : `More fields${hiddenCount ? ` (${hiddenCount})` : ""}`);
      more.type = "button";
      more.id = "cb-more-channels";
      more.setAttribute("aria-expanded", String(this.showMore));
      more.title = this.showMore ? "Hide the optional wells" : "Show Size, Shape, Opacity, small multiples and Tooltip";
      more.addEventListener("click", () => {
        this.showMore = !this.showMore;
        this._renderShelves();
      });
      host.appendChild(more);
    }
    if (this._focusCh) {
      host.querySelector(`.shelf[data-channel="${CSS.escape(this._focusCh)}"] .shelf-select`)?.focus({ preventScroll: true });
      this._focusCh = null;
    }
    this._renderSuggest();
    if (!this.chartInst) this._renderEmpty();
  }

  _channelOf(w) {
    return w.slot ? `slot:${w.slot}` : w.id;
  }

  _well(w) {
    const ch = this._channelOf(w);
    const shelf = el("div", "shelf well");
    shelf.dataset.channel = ch;
    shelf.dataset.kind = w.kind;
    const filled = this._isFilled(ch);
    shelf.classList.toggle("is-filled", filled);
    const head = el("div", "well-head");
    const lab = el("span", "well-label", w.label);
    lab.id = `well-l-${ch.replace(/\W/g, "_")}`;
    head.append(lab);
    const kind = el("span", "well-kind", KIND_LABELS[w.kind] || w.kind);
    kind.dataset.kind = w.kind;
    head.append(kind);
    if (w.required) {
      const req = el("span", `well-req${filled ? " is-met" : ""}`, filled ? "✓" : "Required");
      req.setAttribute("aria-label", filled ? "Required, filled" : "Required");
      head.append(req);
    }
    shelf.append(head);
    shelf.setAttribute("role", "group");
    shelf.setAttribute("aria-labelledby", lab.id);
    shelf.addEventListener("dragover", (ev) => {
      if (!this._drag) return;
      ev.preventDefault();
      const ok = compat(this._drag.kind, w.kind) === "ok";
      ev.dataTransfer.dropEffect = ok ? "copy" : "none";
      shelf.classList.add("drag-over");
    });
    shelf.addEventListener("dragleave", (ev) => {
      if (!shelf.contains(ev.relatedTarget)) shelf.classList.remove("drag-over");
    });
    shelf.addEventListener("drop", (ev) => {
      ev.preventDefault();
      shelf.classList.remove("drag-over");
      const f = ev.dataTransfer.getData("text/plain") || this._drag?.field;
      this._endDrag();
      if (!f) return;
      const info = this.fieldInfo(f);
      if (info && compat(info.kind, w.kind) !== "ok") {
        toast(`${w.label} expects ${KIND_LABELS[w.kind]}; "${f}" is ${KIND_NAME[info.kind]?.toLowerCase() || info.kind}.`, "error");
        return;
      }
      this.assignShelf(ch, f);
      this._flash(ch);
    });

    if (w.multi) {
      const chips = el("div", "cbx-chips");
      for (const f of this.s.tooltip) {
        const chip = el("span", "shelf-chip");
        chip.dataset.kind = this.fieldInfo(f)?.kind || "category";
        chip.append(this._glyph(chip.dataset.kind), el("span", "shelf-chip-name", f));
        const rm = iconBtn("", `Remove ${f} from ${w.label}`, "×");
        rm.addEventListener("click", () => {
          this.dispatch({ type: "SET_CHANNEL", channel: "tooltip", field: f, remove: true });
          this._renderShelves();
          this._debouncedPreview();
        });
        chip.append(rm);
        chips.append(chip);
      }
      const drop = el("div", "well-drop is-multi");
      drop.append(this._fieldSelect(ch, "", w));
      shelf.append(chips, drop);
      return shelf;
    }

    const cur = w.slot ? this.s.slots[w.slot] : this.s.enc[ch];
    if (!cur?.field) {
      const drop = el("div", "well-drop");
      drop.append(this._fieldSelect(ch, "", w));
      shelf.append(drop);
      return shelf;
    }
    const info = this.fieldInfo(cur.field);
    const pill = el("div", "well-pill");
    pill.dataset.kind = info?.kind || "category";
    pill.append(this._glyph(pill.dataset.kind), this._fieldSelect(ch, cur.field, w));
    const col = this.columns.find((c) => c.name === cur.field);
    if (ch === "y") pill.append(this._aggSelect("y"));
    else if (w.slot && (w.kind === "number" || cur.aggregate)) pill.append(this._slotAggSelect(w.slot, cur));
    if (!w.slot && (ch === "time" || (col && isDateType(col)))) pill.append(this._unitSelect(ch, cur));
    const gear = iconBtn("cbx-gear", `${w.label} options`, "⋯");
    gear.setAttribute("aria-haspopup", "dialog");
    gear.addEventListener("click", () =>
      openPopover(gear, (box, close) => this._pillMenu(box, close, w, ch), { className: "kpop-wide", label: `${w.label} options` })
    );
    const rm = iconBtn("cbx-remove", `Remove ${cur.field} from ${w.label}`, "×");
    rm.addEventListener("click", () => this.assignShelf(ch, null));
    pill.append(gear, rm);
    shelf.append(pill);
    return shelf;
  }

  _pillMenu(box, close, w, ch) {
    if (w.slot) {
      const cur = this.s.slots[w.slot];
      const h = el("div", "kpop-title", cur.field);
      h.append(el("span", "muted", ` in ${w.label}`));
      box.append(h);
      box.append(
        row("Aggregate", selectEl([["", "None"], ...AGG_CHOICES.slice(1)], cur.aggregate || "", (v) => {
          this.dispatch({ type: "SET_SLOT", slot: w.slot, field: cur.field, aggregate: v || "" });
          this._renderShelves();
          this._debouncedPreview();
        }, "Aggregate"))
      );
    } else {
      encodingPanel(box, this, ch);
    }
    box.append(section("Field"));
    const rm = el("button", "kpop-item kpop-danger", "Remove from this well");
    rm.type = "button";
    rm.addEventListener("click", () => {
      close();
      this.assignShelf(ch, null);
    });
    box.append(rm);
  }

  _glyph(kind) {
    const g = el("span", "kglyph", KIND_GLYPH[kind] || "·");
    g.dataset.kind = kind;
    g.setAttribute("aria-hidden", "true");
    return g;
  }

  _fieldSelect(ch, value, w) {
    const sel = el("select", "shelf-select");
    sel.dataset.channel = ch;
    sel.setAttribute("aria-label", `${w.label} field`);
    const blank = document.createElement("option");
    blank.value = "";
    blank.textContent = w.multi ? "+ Add a field" : value ? "(none)" : "Drop a field or choose…";
    sel.appendChild(blank);
    const fits = [];
    const other = [];
    for (const f of this.fields) (compat(f.kind, w.kind) === "ok" ? fits : other).push(f);
    const add = (parent, list) => {
      for (const f of list) {
        const o = document.createElement("option");
        o.value = f.name;
        o.textContent = f.name;
        parent.appendChild(o);
      }
    };
    if (other.length && fits.length) {
      const g1 = document.createElement("optgroup");
      g1.label = `Fits ${KIND_LABELS[w.kind] || "this well"}`;
      add(g1, fits);
      const g2 = document.createElement("optgroup");
      g2.label = "Other fields";
      add(g2, other);
      sel.append(g1, g2);
    } else add(sel, this.fields);
    sel.value = value || "";
    sel.addEventListener("change", () => {
      const v = sel.value || null;
      if (w.multi) sel.value = "";
      this.assignShelf(ch, v);
    });
    return sel;
  }

  _aggSelect(ch) {
    const s = el("select", "select select-sm cbx-agg");
    if (ch === "y") s.id = "cb-y-agg";
    s.setAttribute("aria-label", "Y aggregation");
    s.title = "How values are combined";
    for (const [v, t] of AGG_CHOICES) {
      const o = document.createElement("option");
      o.value = v;
      o.textContent = t;
      s.appendChild(o);
    }
    s.value = this.s.enc[ch]?.aggregate || this.s.yAgg;
    s.addEventListener("change", () => {
      this.dispatch({ type: "SET_AGG", aggregate: s.value, channel: ch });
      this._debouncedPreview();
    });
    return s;
  }

  _slotAggSelect(slot, cur) {
    const s = el("select", "select select-sm cbx-agg");
    s.setAttribute("aria-label", "Aggregation");
    for (const [v, t] of [["", "Raw"], ...AGG_CHOICES.slice(1)]) {
      const o = document.createElement("option");
      o.value = v;
      o.textContent = t;
      s.appendChild(o);
    }
    s.value = cur.aggregate || "";
    s.addEventListener("change", () => {
      this.dispatch({ type: "SET_SLOT", slot, field: cur.field, aggregate: s.value });
      this._debouncedPreview();
    });
    return s;
  }

  _unitSelect(ch, e) {
    const s = el("select", "select select-sm cbx-unit");
    s.dataset.channel = ch;
    s.setAttribute("aria-label", "Time unit");
    s.title = "Bucket this time field";
    s.innerHTML = `<option value="">no unit</option>` + TIMEUNITS.map(([v, t]) => `<option value="${v}">by ${t}</option>`).join("");
    s.value = e.timeunit || "";
    s.addEventListener("change", () => {
      if (s.value) e.timeunit = s.value;
      else delete e.timeunit;
      this._debouncedPreview();
    });
    return s;
  }

  _flash(ch) {
    const w = this.shelvesEl.querySelector(`.shelf[data-channel="${CSS.escape(ch)}"]`);
    if (!w) return;
    w.classList.remove("flash");
    void w.offsetWidth;
    w.classList.add("flash");
  }

  /** Re-render wells + preview after a popover/tab mutated state. */
  changed({ shelves = false } = {}) {
    if (shelves) this._renderShelves();
    this._renderMarkBtn();
    this._debouncedPreview();
  }

  // ------------------------------------------------------------------ data pane
  _renderFieldPills() {
    const q = this.searchEl.value.trim().toLowerCase();
    const host = this.pillsEl;
    host.innerHTML = "";
    if (!this.fields.length) {
      host.append(el("div", "cbx-fields-empty", this.source.name || this.source.kind === "sql" ? "This source has no fields." : "Import a table to see its fields here."));
      return;
    }
    const assigned = new Set(this._assignedFields());
    for (const [key, label] of SECTIONS) {
      const items = this.fields.filter((f) => sectionOf(f.kind, f.role) === key && (!q || f.name.toLowerCase().includes(q)));
      if (!items.length) continue;
      const sec = el("section", "cbx-fsec");
      sec.dataset.section = key;
      const open = !this.collapsedSections.has(key) || !!q;
      const head = el("button", "cbx-fsec-head");
      head.type = "button";
      head.setAttribute("aria-expanded", String(open));
      const listId = `cbx-fsec-${key}`;
      head.setAttribute("aria-controls", listId);
      const chev = el("span", "cbx-chev", "▾");
      chev.setAttribute("aria-hidden", "true");
      head.append(chev, el("span", "cbx-fsec-name", label), el("span", "cbx-count", String(items.length)));
      head.addEventListener("click", () => {
        if (this.collapsedSections.has(key)) this.collapsedSections.delete(key);
        else this.collapsedSections.add(key);
        this._renderFieldPills();
      });
      const list = el("div", "field-pills");
      list.id = listId;
      list.setAttribute("role", "list");
      list.hidden = !open;
      for (const f of items) list.appendChild(this._fieldPill(f, assigned.has(f.name)));
      sec.append(head, list);
      host.appendChild(sec);
    }
    if (!host.children.length) host.append(el("div", "cbx-fields-empty", `No field matches "${this.searchEl.value.trim()}".`));
  }

  _fieldPill(f, inUse) {
    const pill = el("div", "field-pill");
    pill.setAttribute("role", "listitem");
    pill.tabIndex = 0;
    pill.draggable = true;
    pill.dataset.field = f.name;
    pill.dataset.kind = f.kind;
    const sel = this.selected.has(f.name);
    pill.classList.toggle("is-selected", sel);
    pill.classList.toggle("in-use", inUse);
    pill.setAttribute("aria-selected", String(sel));
    pill.setAttribute("aria-label", `${f.name}, ${KIND_NAME[f.kind] || f.kind}${inUse ? ", in use" : ""}. Enter adds it to the chart, Space selects it.`);
    pill.title = `${f.name} · ${KIND_NAME[f.kind] || f.kind} (${shortType(f.type)})`;
    const name = el("span", "fname", f.name);
    const tag = el("span", "type-tag", shortType(f.type));
    pill.append(this._glyph(f.kind), name, tag);
    if (inUse) {
      const dot = el("span", "in-use-dot");
      dot.setAttribute("aria-hidden", "true");
      pill.append(dot);
    }
    pill.addEventListener("dragstart", (ev) => {
      ev.dataTransfer.setData("text/plain", f.name);
      ev.dataTransfer.effectAllowed = "copy";
      this._beginDrag(f);
    });
    pill.addEventListener("dragend", () => this._endDrag());
    // single click selects (for suggestions); wait a beat so a double-click only adds the field
    pill.addEventListener("click", (ev) => {
      clearTimeout(this._clickTimer);
      if (ev.detail > 1) return;
      this._clickTimer = setTimeout(() => this._toggleSelected(f.name), 230);
    });
    pill.addEventListener("dblclick", () => {
      clearTimeout(this._clickTimer);
      this.addToBestWell(f.name);
    });
    pill.addEventListener("keydown", (ev) => {
      if (ev.key === "Enter") {
        ev.preventDefault();
        this.addToBestWell(f.name);
      } else if (ev.key === " ") {
        ev.preventDefault();
        this._toggleSelected(f.name);
      } else if (ev.key === "ArrowDown" || ev.key === "ArrowUp") {
        ev.preventDefault();
        const all = [...this.pillsEl.querySelectorAll(".field-pill")].filter((p) => !p.closest("[hidden]"));
        const i = all.indexOf(pill);
        all[Math.max(0, Math.min(all.length - 1, i + (ev.key === "ArrowDown" ? 1 : -1)))]?.focus();
      }
    });
    return pill;
  }

  _toggleSelected(name) {
    if (this.selected.has(name)) this.selected.delete(name);
    else this.selected.add(name);
    const pill = this.pillsEl.querySelector(`.field-pill[data-field="${CSS.escape(name)}"]`);
    if (pill) {
      pill.classList.toggle("is-selected", this.selected.has(name));
      pill.setAttribute("aria-selected", String(this.selected.has(name)));
    }
    this._renderSuggest();
  }

  _beginDrag(f) {
    this._drag = { field: f.name, kind: f.kind };
    this.root.classList.add("is-dragging");
    for (const w of this.shelvesEl.querySelectorAll(".shelf")) {
      const ok = compat(f.kind, w.dataset.kind) === "ok";
      w.classList.toggle("can-drop", ok);
      w.classList.toggle("cannot-drop", !ok);
    }
  }

  _endDrag() {
    if (!this._drag) return;
    this._drag = null;
    this.root.classList.remove("is-dragging");
    for (const w of this.shelvesEl.querySelectorAll(".shelf")) w.classList.remove("can-drop", "cannot-drop", "drag-over");
  }

  /** Double-click / Enter: put a field into the best empty well of the current visual. */
  addToBestWell(name) {
    const info = this.fieldInfo(name);
    if (!info) return;
    if (this.isCustom) {
      toast("The ECharts option editor has no wells. Pick a visual type to place fields.", "info");
      return;
    }
    const all = this._wellDefs().wells;
    const extra = this.s.visual ? [] : wellsFor(this.s.mark).extra.filter((id) => !all.some((w) => w.id === id)).map((id) => ({ id, kind: (EXTRA_WELLS[id] || [])[1] || "any", multi: id === "tooltip", extra: true }));
    const target = bestWell(info.kind, [...all.filter((w) => !w.extra), ...all.filter((w) => w.extra), ...extra], (id) => this._isFilled(id));
    if (!target) {
      toast(`No free well for "${name}" in this visual. Remove a field or pick another visual type.`, "info");
      return;
    }
    if (!all.some((w) => this._channelOf(w) === target)) this.showMore = true;
    this.assignShelf(target, name).then(() => this._flash(target));
  }

  _assignedFields() {
    const out = [];
    for (const ch of SINGLE) if (this.s.enc[ch]?.field) out.push(this.s.enc[ch].field);
    out.push(...this.s.tooltip);
    for (const v of Object.values(this.s.slots || {})) if (v?.field) out.push(v.field);
    return [...new Set(out)];
  }

  // ------------------------------------------------------------------ suggestions
  _renderSuggest() {
    const host = this.suggestEl;
    if (!host) return;
    host.textContent = "";
    const names = [...new Set([...this.selected, ...this._assignedFields()])];
    const picked = names.map((n) => this.fieldInfo(n)).filter(Boolean);
    const head = el("div", "cbx-suggest-head");
    head.append(el("span", "cbx-section-title", "Suggested"));
    host.append(head);
    host.hidden = !picked.length;
    if (!picked.length) return;
    const sugs = suggestVisuals(picked, this.fields, 4).filter((s) => MARKS[s.mark]);
    if (!sugs.length) {
      host.append(el("p", "cbx-suggest-empty", "Add a number or a date to get suggestions."));
      return;
    }
    const strip = el("div", "cbx-suggest-row");
    for (const s of sugs) {
      const b = el("button", "cbx-sug");
      b.type = "button";
      b.dataset.mark = s.mark;
      const ic = el("span", "cbx-sug-icon");
      ic.innerHTML = MARKS[s.mark].icon; // trusted constant
      b.append(ic, el("span", "cbx-sug-name", MARKS[s.mark].label));
      b.setAttribute("aria-label", `${MARKS[s.mark].label}: ${s.label}`);
      b.dataset.tip = `${MARKS[s.mark].label}\n${s.label}`;
      if (!this.s.visual && this.s.mark === s.mark) b.classList.add("active");
      withTip(b);
      b.addEventListener("click", () => {
        hideTip();
        this.applySuggestion(s);
      });
      strip.append(b);
    }
    host.append(strip);
  }

  applySuggestion(sug) {
    this._stopAnim();
    for (const ch of SINGLE) if (this.s.enc[ch]) this.dispatch({ type: "SET_CHANNEL", channel: ch, field: null });
    this.dispatch({ type: "SET_CHANNEL", channel: "tooltip", field: null });
    this._warnTime("");
    this.dispatch({ type: "SET_MARK", mark: sug.mark });
    for (const [ch, f] of Object.entries(sug.enc)) {
      if (ch === "aggregate") continue;
      this.dispatch({ type: "SET_CHANNEL", channel: ch, field: f });
    }
    if (sug.enc.aggregate) this.dispatch({ type: "SET_AGG", channel: "y", aggregate: sug.enc.aggregate });
    this._afterMarkChange();
    this._renderFieldPills();
  }

  // ------------------------------------------------------------------ spec
  buildSpec() {
    const s = this.s;
    const encodings = {};
    if (s.visual) {
      const slots = {};
      for (const [id, v] of Object.entries(s.slots)) {
        if (!v?.field) continue;
        slots[id] = { field: v.field, ...(v.aggregate ? { aggregate: v.aggregate } : {}) };
      }
      encodings.slots = slots;
    } else if (!this.isCustom) {
      const uses = channelsFor(s.mark);
      for (const ch of SINGLE) {
        const e = s.enc[ch];
        if (!e?.field || !uses.has(ch)) continue;
        const o = { field: e.field };
        if (e.aggregate && (ch === "y" || e.aggregate !== "auto")) o.aggregate = e.aggregate;
        if (e.timeunit) o.timeunit = e.timeunit;
        if (e.sort) o.sort = e.sort;
        if (e.title) o.title = e.title;
        const sc = prune(e.scale || {});
        if (Object.keys(sc).length && !(sc.type === "auto" && Object.keys(sc).length === 1)) o.scale = sc;
        encodings[ch] = o;
      }
      if (s.tooltip.length && uses.has("tooltip")) encodings.tooltip = s.tooltip.map((field) => ({ field }));
    }
    const spec = { mark: s.mark, encodings, theme: isDarkTheme() ? "dark" : "light" };
    if (s.visual) spec.visual = s.visual;
    if (s.max_marks !== null && s.max_marks !== undefined) spec.max_marks = s.max_marks;
    if (s.title.trim()) spec.title = s.title.trim();
    if (s.subtitle.trim()) spec.subtitle = s.subtitle.trim();
    if (s.source_note.trim()) spec.source_note = s.source_note.trim();
    const style = prune(s.style);
    if (Object.keys(style).length) spec.style = style;
    const cs = prune(s.color_scale);
    if (cs.type && cs.type !== "auto") spec.color_scale = cs;
    else if (cs.scheme || cs.mid !== undefined) spec.color_scale = { type: cs.type || "auto", ...cs };
    if (s.top_n?.n > 0 && encodings[s.top_n.channel]) spec.top_n = { other_label: "Other", ...s.top_n };
    const fo = prune(s.facet_opts);
    if (Object.keys(fo).length && (encodings.facet_row || encodings.facet_col)) spec.facet_opts = fo;
    const v3 = prune(s.view3d);
    if (Object.keys(v3).length && MARKS_3D.has(s.mark)) spec.view3d = v3;
    if (s.annotations.length) spec.annotations = s.annotations.map((a) => prune(a));
    if (this.isCustom) {
      const r = this._parseCustom();
      if (r.value) spec.raw_option = r.value;
    }
    return spec;
  }

  /** Request body for /api/chart (and /api/chart/html). */
  _body(extra = {}) {
    return { ...this._sourceBody(), spec: this.buildSpec(), ...extra };
  }

  _missingRequired() {
    if (this.isCustom) return [];
    return this._wellDefs().wells.filter((w) => w.required && !this._isFilled(this._channelOf(w)));
  }

  _canPreview() {
    if (!this.source.name && this.source.kind !== "sql") return false;
    if (this.isCustom) return !!this.s.raw_text.trim() && !this._parseCustom().error;
    if (this.s.visual) {
      const filled = Object.values(this.s.slots).some((v) => v?.field);
      return filled && this._missingRequired().length === 0;
    }
    const uses = channelsFor(this.s.mark);
    const any = SINGLE.some((ch) => uses.has(ch) && this.s.enc[ch]?.field) || this.s.tooltip.length > 0;
    if (!any) return false;
    // maps need both their location wells; everything else previews as soon as one field is placed
    if (this.s.mark === "choropleth") return !!this.s.enc.geo?.field;
    if (this.s.mark === "geo_scatter" || this.s.mark === "globe") return !!(this.s.enc.latitude?.field && this.s.enc.longitude?.field);
    return true;
  }

  async updatePreview() {
    if (this.isCustom && this._parseCustom().error) return;
    if (!this._canPreview()) {
      this._clearCanvas(this.isCustom ? CUSTOM_MSG : PICK_MSG);
      return;
    }
    const yCol = this.columns.find((c) => c.name === this.s.enc.y?.field);
    const yAgg = this.s.enc.y?.aggregate || this.s.yAgg;
    if (!this.s.visual && channelsFor(this.s.mark).has("y") && yCol && isTextType(yCol.type) && NUMERIC_AGGS.includes(yAgg)) {
      this._clearCanvas(
        `"${yCol.name}" is text, so it can't be ${yAgg === "sum" ? "summed" : "aggregated with " + yAgg}. Set the aggregation to Count, or choose a numeric field for Y.`
      );
      return;
    }
    const req = ++this._req;
    this.statusEl.textContent = "Rendering…";
    this.canvasEl.parentElement.classList.add("is-busy");
    try {
      const data = await apiFetch("/api/chart", { method: "POST", body: JSON.stringify(this._body()) });
      if (req !== this._req) return; // cleared / changed since this request started
      this._applyResult(data);
    } catch (err) {
      if (req !== this._req) return;
      this.statusEl.textContent = `Error: ${err.message}`;
      if (!this.chartInst) this._renderEmpty(`The chart could not be drawn: ${err.message}`, true);
    } finally {
      if (req === this._req) this.canvasEl.parentElement.classList.remove("is-busy");
    }
  }

  _applyResult(data) {
    this.lastOption = data.option;
    this.lastSpecOut = data.spec || null;
    this.statusEl.textContent = describeMeta(data, this.buildSpec(), "", this.visualDef?.label);
    this._updateSamplingBadge(data.meta, data.rows);
    this._geoNotice(data.meta);
    this._calcNotice(data.warnings);
    this.mountOption(data.option, data.table);
  }

  _calcNotice(warnings) {
    const box = warningBox(warnings);
    this.calcWarn.replaceChildren(...(box ? [box] : []));
  }

  _geoNotice(meta) {
    const n = Number(meta?.unmatched_geo || 0);
    this.geoNotice.hidden = !(n > 0);
    this.geoNotice.textContent = n > 0
      ? `${fmtN(n)} ${n === 1 ? "location wasn't" : "locations weren't"} recognised. Use country names or ISO-3 codes (for example "France" or "FRA").`
      : "";
  }

  _validateSaveName() {
    const raw = this.saveNameInput.value.trim();
    const ok = raw === "" || validChartName(raw);
    this.saveBtn.disabled = !ok;
    this.saveNameInput.setAttribute("aria-invalid", ok ? "false" : "true");
    this.saveHint.textContent = "";
    if (!ok) {
      const slug = slugifyChartName(raw);
      this.saveHint.append("Chart names may only contain letters, digits, '_' and '-' (no spaces). ");
      if (slug) {
        const use = el("button", "btn btn-ghost btn-sm", `Use "${slug}"`);
        use.type = "button";
        use.addEventListener("click", () => {
          this.saveNameInput.value = slug;
          this._validateSaveName();
        });
        this.saveHint.appendChild(use);
      }
    }
    return ok;
  }

  async saveChart() {
    if (!this._validateSaveName()) return;
    const name = this.saveNameInput.value.trim() || slugifyChartName(this.s.title) || `chart_${Date.now()}`;
    if (!this._canPreview()) {
      toast("Add the required fields (or write a custom option) before saving", "error");
      return;
    }
    try {
      const data = await apiFetch("/api/chart", { method: "POST", body: JSON.stringify(this._body({ save: name })) });
      this._applyResult(data);
      this.saveNameInput.value = name;
      toast(`Saved chart "${name}"`, "success");
      if (this.onChartSaved) this.onChartSaved(name);
    } catch (err) {
      toast(err.message, "error");
    }
  }

  async loadSaved(name, { autoTitle = false } = {}) {
    try {
      const data = await apiFetch(`/api/charts/${encodeURIComponent(name)}?theme=${isDarkTheme() ? "dark" : "light"}`);
      const spec = data.spec || {};
      const src = data.source;
      const known = (t) => this.tables.some((x) => x.name === t) || this.views.some((x) => x.name === t);
      this._stopAnim();
      if (src?.table && known(src.table)) {
        this.tableSel.value = src.table;
        await this.selectTable(src.table, true);
      } else if (src?.sql) {
        const res = await apiFetch("/api/query", { method: "POST", body: JSON.stringify({ sql: src.sql, limit: 1 }) });
        this.columns = (res.columns || []).map((c) => (typeof c === "string" ? { name: c, type: "VARCHAR" } : c));
        this.source = { kind: "sql", sql: src.sql, label: `Query for ${name}` };
        this._renderSourceSelect();
        this.fields = fieldInfos(this.columns, null);
        this._loadKinds();
        this._renderFieldPills();
      }
      this._warnTime("");
      this._fromSpec(spec, { name, autoTitle });
      this._syncInputsFromState();
      this._renderMarkBtn();
      this._renderGallery();
      this._renderShelves();
      this._renderFieldPills();
      if (this.activeTab !== "build") this._renderTabPanel();
      this.lastOption = data.option;
      this.statusEl.textContent = describeMeta(data, spec, `Loaded "${name}" · `, this.visualDef?.label);
      this._updateSamplingBadge(data.meta, data.rows);
      this._geoNotice(data.meta);
      this._calcNotice(data.warnings);
      this.mountOption(data.option, data.table);
    } catch (err) {
      toast(err.message, "error");
    }
  }

  _fromSpec(spec, { name = "", autoTitle = false } = {}) {
    this.dispatch({ type: "LOAD_SAVED", spec, name, source: this.source, autoTitle });
    const s = this.s;
    if (this.isCustom && !s.raw_text) s.raw_text = STARTER_OPTION;
    this.showMore = false;
    if (s.facet_opts.shared_x !== undefined || s.facet_opts.shared_y !== undefined) this.showMore = true;
    if (s.enc.shape || s.enc.opacity || s.enc.facet_row || s.enc.facet_col) this.showMore = true;
  }

  // ------------------------------------------------------------------ canvas + animation
  mountOption(option, table) {
    if (!window.echarts) return;
    const tok = ++this._mountTok;
    if (needsGl(option) && !glLoaded()) {
      const prev = this.statusEl.textContent;
      this.statusEl.textContent = "Loading the 3D renderer…";
      ensureGl()
        .then(() => {
          if (tok !== this._mountTok) return;
          this.statusEl.textContent = prev;
          this.mountOption(option, table);
        })
        .catch((err) => {
          if (tok === this._mountTok) this.statusEl.textContent = `Error: ${err.message}`;
        });
      return;
    }
    this._stopAnim();
    this._lastTable = table;
    if (this.chartInst) this.chartInst.dispose();
    this.chartInst = window.echarts.init(this.canvasEl, isDarkTheme() ? "dark" : null, { renderer: "canvas" });
    this.canvasEl.parentElement.classList.remove("is-busy");
    // our own playback bar drives the timeline; ECharts' bar is hidden so only one control shows.
    // The editable title above the card is the chart's title, so the preview drops its own copy.
    const opt = polishOption(hideTimeline(option), { card: true });
    opt.backgroundColor = "transparent";
    if (opt.baseOption) opt.baseOption.backgroundColor = "transparent";
    this._fit3d(opt.baseOption || opt);
    try {
      this.chartInst.setOption(opt, true);
    } catch (err) {
      this.statusEl.textContent = `Error: ${err.message}`;
      return;
    }
    this.emptyEl.hidden = true;
    this._setupAnim(option);
    this._bindAnnotateClick();
    this._renderNote();
    attachChartData(this.dataEl, this.canvasEl, option, "Live chart preview data", table);
  }

  /** A 3D box framed for a wide canvas clips in a narrow one: pull the camera back to fit. */
  _fit3d(o) {
    const vc = o?.grid3D?.viewControl;
    if (!vc || this.s.view3d.distance) return;
    const w = this.canvasEl.clientWidth || 1;
    const h = this.canvasEl.clientHeight || 1;
    const base = Number(vc.distance) || 200;
    vc.distance = Math.round(base * Math.max(1, Math.min(1.8, (h * 1.35) / w)));
  }

  _renderNote() {
    // the chart itself renders the source note (kalq-viz); keep this node empty to avoid a duplicate
    this.noteEl.hidden = true;
    this.noteEl.textContent = "";
  }

  /** Friendly, illustration-free empty state that says what to do next. */
  _renderEmpty(msg, isError = false) {
    const host = this.emptyEl;
    host.textContent = "";
    host.hidden = false;
    host.classList.toggle("is-error", !!isError);
    const box = el("div", "cbx-empty-box");
    const hasSource = !!(this.source.name || this.source.kind === "sql");
    const missing = this._missingRequired();
    const vis = this.s.visual ? this.visualDef?.label || this.s.visual : MARKS[this.s.mark]?.label || "chart";
    let title;
    let body;
    if (!hasSource) {
      title = "No data yet";
      body = "Import a CSV, Parquet or Excel file from the sidebar, then come back to chart it.";
    } else if (isError || (msg && msg !== PICK_MSG && msg !== CUSTOM_MSG)) {
      title = isError ? "Something needs fixing" : "Almost there";
      body = msg;
    } else if (this.isCustom) {
      title = "Write an ECharts option";
      body = "Edit the JSON in the Visualize pane; the preview appears here as soon as it is valid.";
    } else if (!this._assignedFields().length) {
      title = "Start with a field";
      body = "Drag a field from Data onto a well in Visualize, or double-click a field and it goes to the best place.";
    } else if (missing.length) {
      title = `Add ${missing.map((w) => w.label).join(" and ")}`;
      body = `This ${vis} needs ${missing.map((w) => `${w.label} (${KIND_LABELS[w.kind] || "any field"})`).join(" and ")} before it can be drawn.`;
    } else {
      title = "Ready when you are";
      body = msg || PICK_MSG;
    }
    box.append(el("h3", "", title), el("p", "", body));
    if (hasSource && !isError && !this.isCustom && !this._assignedFields().length) {
      const steps = el("ol", "cbx-steps");
      for (const [n, t, d] of [
        ["1", "Pick a visual", "Choose a type in the gallery, or a suggestion."],
        ["2", "Add fields", "Each well says what kind of field it wants."],
        ["3", "Save", "Name it and save; it joins your dashboards."],
      ]) {
        const li = el("li");
        li.append(el("span", "cbx-step-n", n), el("b", "", t), el("span", "", d));
        steps.append(li);
      }
      box.append(steps);
    }
    host.append(box);
  }

  _bindAnnotateClick() {
    const inst = this.chartInst;
    inst.on("click", (p) => {
      if (!this.annotateMode) return;
      const v = Array.isArray(p.value) ? p.value : p.data?.value;
      let x;
      let y;
      if (Array.isArray(v) && v.length >= 2) [x, y] = v;
      else if (p.name !== undefined && typeof p.value === "number") [x, y] = [p.name, p.value];
      else return;
      this.s.annotations.push({ kind: "point", x, y, label: `${x}, ${y}` });
      toast("Annotation added. Edit its label under Story.", "success");
      if (this.activeTab === "story") this._renderTabPanel();
      this._debouncedPreview();
    });
    inst.getZr().on("mousemove", () => {
      this.canvasEl.style.cursor = this.annotateMode ? "crosshair" : "";
    });
  }

  _bindAnim() {
    const $ = (id) => document.getElementById(id);
    const go = (i) => {
      if (!this.chartInst || !this.animFrames.length) return;
      const n = this.animFrames.length;
      const idx = ((i % n) + n) % n;
      this.chartInst.dispatchAction({ type: "timelineChange", currentIndex: idx });
      this._syncAnim(idx);
    };
    $("cb-anim-prev").addEventListener("click", () => go(Number($("cb-anim-scrub").value) - 1));
    $("cb-anim-next").addEventListener("click", () => go(Number($("cb-anim-scrub").value) + 1));
    $("cb-anim-scrub").addEventListener("input", (ev) => go(Number(ev.target.value)));
    $("cb-anim-play").addEventListener("click", () => this._setPlaying(!this.animPlaying));
  }

  /** Playback is driven here (not by ECharts' hidden timeline) so there is exactly one visible control. */
  _setPlaying(playing) {
    this.animPlaying = playing;
    const b = document.getElementById("cb-anim-play");
    b.textContent = playing ? "Pause" : "Play";
    b.setAttribute("aria-label", playing ? "Pause animation" : "Play animation");
    b.setAttribute("aria-pressed", String(playing));
    clearInterval(this._animTimer);
    this._animTimer = null;
    if (playing && this.chartInst && this.animFrames.length > 1) {
      this._animTimer = setInterval(() => {
        const scrub = document.getElementById("cb-anim-scrub");
        const n = this.animFrames.length;
        const idx = (Number(scrub.value) + 1) % n;
        this.chartInst?.dispatchAction({ type: "timelineChange", currentIndex: idx });
        this._syncAnim(idx);
      }, this._animInterval);
    }
  }

  _syncAnim(idx) {
    const scrub = document.getElementById("cb-anim-scrub");
    scrub.value = String(idx);
    scrub.setAttribute("aria-valuetext", String(this.animFrames[idx] ?? ""));
    document.getElementById("cb-anim-label").textContent = String(this.animFrames[idx] ?? "");
  }

  _setupAnim(option) {
    const tl = option?.baseOption?.timeline;
    this.animFrames = tl?.data || [];
    this.animEl.hidden = !this.animFrames.length;
    if (!this.animFrames.length) return;
    const scrub = document.getElementById("cb-anim-scrub");
    scrub.max = String(this.animFrames.length - 1);
    scrub.setAttribute("aria-valuetext", "");
    this._syncAnim(0);
    this._animInterval = Math.max(300, Number(tl.playInterval) || 1500);
    this._setPlaying(tl.autoPlay !== false);
  }

  /** Stop playback and drop the timeline: used before every re-mount, clear, and mark/table switch. */
  _stopAnim() {
    this._req += 1; // invalidate any in-flight preview so it cannot resurrect the old chart
    this.animFrames = [];
    this.animPlaying = false;
    this.animEl.hidden = true;
    const scrub = document.getElementById("cb-anim-scrub");
    scrub.max = "0";
    scrub.value = "0";
    document.getElementById("cb-anim-label").textContent = "";
    this._setPlaying(false);
  }

  rerenderTheme() {
    if (this.lastOption) this.updatePreview(); // re-render with the new theme's text colours
  }

  resize() {
    if (this.chartInst) this.chartInst.resize();
  }

  _clearCanvas(msg) {
    this._stopAnim();
    this._mountTok += 1;
    this._updateSamplingBadge(null);
    this._geoNotice(null);
    this._calcNotice(null);
    this.statusEl.textContent = msg;
    this.lastOption = null;
    if (this.chartInst) {
      this.chartInst.dispose();
      this.chartInst = null;
    }
    this.canvasEl.parentElement.classList.remove("is-busy");
    this.noteEl.hidden = true;
    this.dataEl.innerHTML = "";
    this.canvasEl.removeAttribute("aria-description");
    this._renderEmpty(msg);
  }

  // ------------------------------------------------------------------ export
  exportAs(kind) {
    if (!this.chartInst || !this.lastOption) return toast("Build a chart first", "error");
    const name = this.saveNameInput.value.trim() || this.s.title.trim() || "chart";
    const gl = MARKS_3D.has(this.s.mark) || needsGl(this.lastOption);
    // 2D charts re-render off-screen (full layout, title kept); 3D keeps the live WebGL canvas
    const png = (pixelRatio) => exportPng(this.chartInst, name, { option: gl ? null : this.lastOption, pixelRatio });
    if (kind === "png") png(2);
    else if (kind === "png3x") png(3);
    else if (kind === "svg") {
      if (gl) return toast(SVG_3D_NOTE, "error");
      exportSvg(this.chartInst, this.lastOption, name);
    }
    else exportHtmlSpec(this._body(), name);
  }

  closePopovers() {
    closePopover();
    hideTip();
  }
}

/** "6,087 rows · sampled to 5,000 · aggregated by year" */
export function describeMeta(data, spec, prefix = "", visualLabel = "") {
  const m = data.meta;
  const markName = visualLabel || MARKS[data.mark]?.label || data.mark;
  if (!m) return `${prefix}${markName} · ${fmtN(data.rows)} row(s)`;
  const parts = [];
  const plotted = Number(m.rows_plotted ?? data.rows);
  const src = m.rows_source;
  parts.push(`${fmtN(src ?? plotted)} row${(src ?? plotted) === 1 ? "" : "s"}`);
  if (m.sampled) parts.push(`sampled to ${fmtN(plotted)}`);
  if (m.aggregated) {
    const enc = spec?.encodings || {};
    const by = enc.time?.timeunit
      ? enc.time.timeunit
      : enc.x?.timeunit || enc.x?.field || enc.time?.field || null;
    parts.push(by ? `aggregated by ${by}` : "aggregated");
    if (src !== undefined && src !== null && plotted !== src) parts.push(`${fmtN(plotted)} plotted`);
  }
  for (const n of m.notes || []) parts.push(n);
  return `${prefix}${markName} · ${parts.join(" · ")}`;
}

function shortType(t) {
  const u = String(t || "").toUpperCase();
  if (/INT|HUGEINT/.test(u)) return "int";
  if (/DOUBLE|FLOAT|REAL|DECIMAL/.test(u)) return "num";
  if (/TIMESTAMP|DATE|TIME/.test(u)) return "time";
  if (/CHAR|TEXT|STRING/.test(u)) return "text";
  if (/BOOL/.test(u)) return "bool";
  return u.slice(0, 5).toLowerCase();
}
