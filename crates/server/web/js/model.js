// Model tab: interactive diagram of tables and relationships (SVG, no libraries).
// Talks to /api/model* only. Geometry / auto-layout / Mermaid live in model-layout.js.

import { apiFetch, toast } from "./api.js";
import { undoToast } from "./ui.js";
import {
  CARD_W, HEAD_H, ROW_H, PAD_Y, anchors, arrowPoints, autoLayout, cardHeight, curve, manyMark, oneMark,
  toMermaid, visibleColumns,
} from "./model-layout.js";

const SVGNS = "http://www.w3.org/2000/svg";
const MIN_K = 0.1;
const MAX_K = 2.5;

function el(tag, attrs = {}, kids = []) {
  const n = document.createElementNS(SVGNS, tag);
  for (const [k, v] of Object.entries(attrs)) if (v !== undefined && v !== null) n.setAttribute(k, v);
  for (const c of kids) n.appendChild(c);
  return n;
}
function h(tag, cls, text) {
  const n = document.createElement(tag);
  if (cls) n.className = cls;
  if (text !== undefined) n.textContent = text;
  return n;
}
const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
const fmtInt = (n) => (n == null ? "" : Number(n).toLocaleString("en-US"));
const isTyping = (ev) => /^(INPUT|TEXTAREA|SELECT)$/.test(ev.target?.tagName || "") || ev.target?.isContentEditable;

let measureCtx = null;
const measureCache = new Map();
function textWidth(text, font) {
  if (!measureCtx) measureCtx = document.createElement("canvas").getContext("2d");
  const key = font + "|" + text;
  let w = measureCache.get(key);
  if (w === undefined) {
    measureCtx.font = font;
    w = measureCtx.measureText(text).width;
    measureCache.set(key, w);
  }
  return w;
}
function fit(text, font, max) {
  if (textWidth(text, font) <= max) return text;
  let lo = 0;
  let hi = text.length;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (textWidth(text.slice(0, mid) + "…", font) <= max) lo = mid;
    else hi = mid - 1;
  }
  return text.slice(0, Math.max(1, lo)) + "…";
}

const ICONS = {
  number: '<path d="M4.6 2 3.8 10M8.2 2 7.4 10M2 4.6h8.4M1.6 7.6H10"/>',
  text: '<path d="M2.4 3h7.2M6 3v6.6"/>',
  date: '<rect x="1.8" y="2.8" width="8.4" height="7.4" rx="1.6"/><path d="M1.8 5.6h8.4M4.2 1.6v2M7.8 1.6v2"/>',
  bool: '<rect x="1.4" y="3.6" width="9.2" height="4.8" rx="2.4"/><circle cx="8.2" cy="6" r="1.2" class="fillme"/>',
};
const KEY_PATH = "M3.4 7.6a2.4 2.4 0 1 1 1.7-.7L9.6 11.4M7.6 9.4l1.2-1.2M8.8 10.6l1.2-1.2";

function el_icon(cls, x, y) {
  const g = el("g", { class: `micon ic-${cls}`, transform: `translate(${x} ${y})` });
  g.innerHTML = `<rect class="ic-bg" width="16" height="16" rx="4.5"/><g transform="translate(2 2)" class="ic-fg">${ICONS[cls] || ICONS.text}</g>`;
  return g;
}

export class ModelView {
  /** @param {HTMLElement} panel  @param {{onOpenTable?:(name:string)=>void}} opts */
  constructor(panel, opts = {}) {
    this.panel = panel;
    this.opts = opts;
    this.model = { tables: [], relationships: [], layout: {} };
    this.pos = new Map();
    this.size = new Map();
    this.cards = new Map();
    this.edges = new Map();
    this.adj = new Map();
    this.expanded = new Set();
    this.view = { x: 40, y: 40, k: 1 };
    this.sel = { table: null, rel: null };
    this.hoverT = null;
    this.loaded = false;
    this.suggestions = [];
    this.fontFamily = "ui-sans-serif, -apple-system, system-ui, sans-serif";
    this.dirty = new Set();
    this.build();
  }

  // ---------------------------------------------------------------- scaffolding

  build() {
    const p = this.panel;
    p.classList.add("model-root");
    p.innerHTML = "";
    const bar = h("div", "m-toolbar");
    const left = h("div", "m-tb-left");
    left.append(h("h1", "panel-title", "Model"), (this.subtitle = h("span", "muted m-sub", "")));
    const searchWrap = h("div", "m-search");
    this.search = h("input", "input input-sm");
    this.search.type = "search";
    this.search.placeholder = "Find a table or column  ( / )";
    this.search.setAttribute("aria-label", "Search tables and columns");
    this.results = h("div", "m-results");
    this.results.hidden = true;
    searchWrap.append(this.search, this.results);
    const right = h("div", "m-tb-right");
    this.suggestBtn = h("button", "btn btn-secondary btn-sm", "Suggest relationships");
    this.suggestBtn.type = "button";
    this.suggestBtn.id = "model-suggest-btn";
    this.layoutBtn = h("button", "btn btn-secondary btn-sm", "Auto-layout");
    this.layoutBtn.type = "button";
    this.layoutBtn.id = "model-layout-btn";
    this.fitBtn = h("button", "btn btn-secondary btn-sm", "Fit");
    this.fitBtn.type = "button";
    this.fitBtn.title = "Fit to screen (F)";
    this.fitBtn.id = "model-fit-btn";
    this.exportBtn = h("button", "btn btn-secondary btn-sm", "Export");
    this.exportBtn.type = "button";
    this.exportBtn.id = "model-export-btn";
    this.exportBtn.setAttribute("aria-haspopup", "menu");
    right.append(this.suggestBtn, this.layoutBtn, this.fitBtn, this.exportBtn);
    bar.append(left, searchWrap, right);

    this.stage = h("div", "m-stage");
    this.stage.tabIndex = 0;
    this.stage.setAttribute("aria-label", "Data model diagram. Arrow keys move the selected table, Delete removes the selected relationship, F fits the view.");
    this.svg = el("svg", { class: "m-svg", width: "100%", height: "100%" });
    this.svg.innerHTML = `<defs><pattern id="mgrid" width="28" height="28" patternUnits="userSpaceOnUse"><circle cx="1.5" cy="1.5" r="1.1" class="m-dot"/></pattern></defs>`;
    this.grid = el("rect", { width: "100%", height: "100%", fill: "url(#mgrid)", class: "m-bg" });
    this.vp = el("g", { class: "m-vp" });
    this.gEdges = el("g", { class: "m-edges" });
    this.gCards = el("g", { class: "m-cards" });
    this.gTemp = el("g", { class: "m-temp" });
    this.vp.append(this.gEdges, this.gCards, this.gTemp);
    this.svg.append(this.grid, this.vp);
    this.stage.appendChild(this.svg);

    this.empty = h("div", "m-empty");
    this.empty.hidden = true;
    this.hint = h("div", "m-hint");
    this.hint.hidden = true;

    // zoom cluster
    const zc = h("div", "m-zoom");
    this.zoomOut = h("button", "m-zbtn", "−");
    this.zoomOut.type = "button";
    this.zoomOut.setAttribute("aria-label", "Zoom out");
    this.zoomIn = h("button", "m-zbtn", "+");
    this.zoomIn.type = "button";
    this.zoomIn.setAttribute("aria-label", "Zoom in");
    this.zoomLabel = h("span", "m-zlabel", "100%");
    zc.append(this.zoomOut, this.zoomLabel, this.zoomIn);

    // minimap
    this.mm = el("svg", { class: "m-mm-svg", viewBox: "0 0 180 120" });
    this.mmWrap = h("div", "m-minimap");
    this.mmWrap.setAttribute("aria-label", "Minimap");
    this.mmWrap.appendChild(this.mm);

    this.pop = h("div", "m-pop");
    this.pop.hidden = true;
    this.side = h("aside", "m-side");
    this.side.hidden = true;
    this.side.setAttribute("aria-label", "Suggested relationships");

    this.stage.append(this.empty, this.hint, zc, this.pop, this.side, this.mmWrap);
    p.append(bar, this.stage);

    this.bind();
    this.installEdgeClicks();
  }

  bind() {
    const svg = this.svg;
    svg.addEventListener("pointerdown", (e) => this.onPointerDown(e));
    svg.addEventListener("pointermove", (e) => this.onPointerMove(e));
    svg.addEventListener("pointerup", (e) => this.onPointerUp(e));
    svg.addEventListener("pointercancel", (e) => this.onPointerUp(e, true));
    svg.addEventListener("pointerover", (e) => {
      if (this.drag) return;
      const c = e.target.closest?.(".mcard");
      this.setHover(c ? c.dataset.t : null);
    });
    svg.addEventListener("pointerleave", () => !this.drag && this.setHover(null));
    svg.addEventListener("wheel", (e) => this.onWheel(e), { passive: false });
    svg.addEventListener("dblclick", (e) => {
      const c = e.target.closest?.(".mhead");
      if (c) this.opts.onOpenTable?.(c.closest(".mcard").dataset.t);
    });
    this.stage.addEventListener("keydown", (e) => this.onKey(e));
    this.stage.addEventListener("pointerdown", () => {
      if (document.activeElement !== this.stage && !isTyping({ target: document.activeElement })) this.stage.focus({ preventScroll: true });
    });
    this.zoomIn.addEventListener("click", () => this.zoomBy(1.25));
    this.zoomOut.addEventListener("click", () => this.zoomBy(1 / 1.25));
    this.fitBtn.addEventListener("click", () => this.fitView(true));
    this.layoutBtn.addEventListener("click", () => this.runAutoLayout());
    this.suggestBtn.addEventListener("click", () => this.toggleSuggestions());
    this.exportBtn.addEventListener("click", () => this.openExportMenu());
    this.search.addEventListener("input", () => this.renderSearch());
    this.search.addEventListener("focus", () => this.renderSearch());
    this.search.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        const first = this.results.querySelector("button");
        if (first) first.click();
      } else if (e.key === "Escape") {
        this.search.value = "";
        this.results.hidden = true;
        this.search.blur();
      }
    });
    document.addEventListener("pointerdown", (e) => {
      if (!this.results.hidden && !e.target.closest?.(".m-search")) this.results.hidden = true;
      if (!this.pop.hidden && !e.target.closest?.(".m-pop") && !e.target.closest?.(".medge")) this.closePop();
    });
    const mmMove = (e) => {
      if (!this.mmDrag) return;
      const r = this.mm.getBoundingClientRect();
      const mx = ((e.clientX - r.left) / r.width) * 180;
      const my = ((e.clientY - r.top) / r.height) * 120;
      const wx = (mx - this.mmT.ox) / this.mmT.s;
      const wy = (my - this.mmT.oy) / this.mmT.s;
      const sr = this.svg.getBoundingClientRect();
      this.view.x = sr.width / 2 - wx * this.view.k;
      this.view.y = sr.height / 2 - wy * this.view.k;
      this.applyView();
    };
    this.mm.addEventListener("pointerdown", (e) => {
      this.mmDrag = true;
      this.mm.setPointerCapture(e.pointerId);
      mmMove(e);
    });
    this.mm.addEventListener("pointermove", mmMove);
    this.mm.addEventListener("pointerup", () => (this.mmDrag = false));
    window.addEventListener("resize", () => this.loaded && this.panel.offsetParent && this.applyView());
    new ResizeObserver(() => this.applyView()).observe(this.stage);
  }

  // ---------------------------------------------------------------- data

  activate() {
    if (!this._act) this._act = this.doActivate().finally(() => (this._act = null));
    return this._act;
  }

  async doActivate() {
    try {
      this.fontFamily = getComputedStyle(this.panel).fontFamily || this.fontFamily;
      await this.load();
    } catch (err) {
      toast(`Could not load the model: ${err.message}`, "error");
    }
    requestAnimationFrame(() => {
      if (!this.fitted && this.model.tables.length) this.fitView(false);
      this.fitted = true;
      this.stage.focus({ preventScroll: true });
    });
    this.prefetchSuggestions();
  }

  async load() {
    const data = await apiFetch("/api/model");
    this.model = data;
    this.loaded = true;
    this.ingest();
    this.render();
    if (this.dirty.size) this.queueSave();
  }

  /** Index relationships, compute card sizes, place tables that have no saved position. */
  ingest() {
    const m = this.model;
    this.adj = new Map(m.tables.map((t) => [t.name, new Set()]));
    this.linked = new Map(m.tables.map((t) => [t.name, new Set()]));
    this.role = new Map();
    for (const r of m.relationships) {
      if (r.broken) continue;
      this.adj.get(r.from.table)?.add(r.to.table);
      this.adj.get(r.to.table)?.add(r.from.table);
      this.linked.get(r.from.table)?.add(r.from.column);
      this.linked.get(r.to.table)?.add(r.to.column);
    }
    const asFrom = new Set();
    const asTo = new Set();
    for (const r of m.relationships) {
      asFrom.add(r.from.table);
      asTo.add(r.to.table);
    }
    for (const t of m.tables) {
      this.role.set(t.name, asFrom.has(t.name) && !asTo.has(t.name) ? "fact" : asTo.has(t.name) && !asFrom.has(t.name) ? "dimension" : "");
    }
    this.vis = new Map();
    for (const t of m.tables) {
      const v = visibleColumns(t, this.linked.get(t.name), this.expanded.has(t.name));
      this.vis.set(t.name, v);
      this.size.set(t.name, cardHeight(v) + (this.expanded.has(t.name) && v.total > 9 ? 24 : 0));
    }
    const names = new Set(m.tables.map((t) => t.name));
    for (const k of [...this.pos.keys()]) if (!names.has(k)) this.pos.delete(k);
    const missing = [];
    for (const t of m.tables) {
      const saved = m.layout?.[t.name];
      if (saved && Number.isFinite(saved.x) && Number.isFinite(saved.y)) {
        if (!this.pos.has(t.name) || !this.dirty.has(t.name)) this.pos.set(t.name, { x: saved.x, y: saved.y });
      } else if (!this.pos.has(t.name)) missing.push(t);
    }
    if (missing.length) {
      const nodes = missing.map((t) => ({ name: t.name, h: this.size.get(t.name) }));
      const set = new Set(missing.map((t) => t.name));
      const edges = m.relationships.filter((r) => set.has(r.from.table) && set.has(r.to.table)).map((r) => ({ from: r.from.table, to: r.to.table }));
      const placed = autoLayout(nodes, edges);
      let ox = 0;
      let oy = 0;
      if (this.pos.size) {
        let maxX = -Infinity;
        let minY = Infinity;
        for (const [n, p] of this.pos) {
          if (set.has(n)) continue;
          maxX = Math.max(maxX, p.x + CARD_W);
          minY = Math.min(minY, p.y);
        }
        if (maxX > -Infinity) (ox = maxX + 140), (oy = minY);
      }
      for (const [n, p] of Object.entries(placed)) {
        this.pos.set(n, { x: p.x + ox, y: p.y + oy });
        this.dirty.add(n);
      }
    }
  }

  // ---------------------------------------------------------------- rendering

  render() {
    const m = this.model;
    this.gCards.innerHTML = "";
    this.gEdges.innerHTML = "";
    this.cards.clear();
    this.edges.clear();
    const nT = m.tables.length;
    this.subtitle.textContent = `${nT} table${nT === 1 ? "" : "s"} · ${m.relationships.length} relationship${m.relationships.length === 1 ? "" : "s"}`;
    this.empty.hidden = nT > 0;
    if (!nT) {
      this.empty.innerHTML = "";
      this.empty.append(h("strong", "", "No tables yet"), h("span", "muted", "Import a CSV, Parquet or Excel file and its tables appear here."));
    }
    for (const t of m.tables) this.gCards.appendChild(this.buildCard(t));
    for (const r of m.relationships) {
      if (r.broken) continue;
      this.gEdges.appendChild(this.buildEdge(r));
    }
    this.updateAllEdges();
    this.updateHint();
    this.applyFocus();
    this.drawMinimap();
    this.applyView();
    if (this.sel.rel && !this.edges.has(this.sel.rel)) this.sel.rel = null;
    if (this.sel.table && !this.cards.has(this.sel.table)) this.sel.table = null;
    this.applySelection();
  }

  updateHint() {
    const many = this.model.tables.length >= 2;
    this.hint.hidden = !(many && !this.model.relationships.length);
    if (!this.hint.hidden && !this.hint.firstChild) {
      this.hint.append(h("span", "", "Drag a column onto another table’s column to relate them."));
      const b = h("button", "btn btn-primary btn-sm", "Suggest relationships");
      b.type = "button";
      b.addEventListener("click", () => this.toggleSuggestions(true));
      this.hint.append(b);
    }
  }

  buildCard(t) {
    const vis = this.vis.get(t.name);
    const hgt = this.size.get(t.name);
    const kind = t.kind || "table";
    const p = this.pos.get(t.name) || { x: 0, y: 0 };
    const g = el("g", { class: `mcard k-${kind}`, "data-t": t.name, transform: `translate(${p.x} ${p.y})` });
    const nameFont = `600 14px ${this.fontFamily}`;
    const subFont = `12px ${this.fontFamily}`;
    const badgeW = kind.length * 6.6 + 14;
    g.append(
      el("rect", { class: "mshadow", x: 0, y: 3, width: CARD_W, height: hgt, rx: 13 }),
      el("rect", { class: "mbody", x: 0, y: 0, width: CARD_W, height: hgt, rx: 13 }),
      el("path", { class: "mhead-bg", d: `M0 ${HEAD_H}V13a13 13 0 0 1 13-13h${CARD_W - 26}a13 13 0 0 1 13 13V${HEAD_H}Z` }),
      el("rect", { class: "mhead-line", x: 0, y: HEAD_H - 0.5, width: CARD_W, height: 1 }),
    );
    const name = el("text", { class: "mname", x: 14, y: 23 });
    name.textContent = fit(t.name, nameFont, CARD_W - 28 - badgeW - 6);
    const sub = el("text", { class: "msub", x: 14, y: 41 });
    const role = this.role.get(t.name);
    sub.textContent = `${fmtInt(t.rows)} rows${role ? " · " + role : ""}`;
    const badge = el("g", { class: "mbadge", transform: `translate(${CARD_W - 12 - badgeW} 9)` });
    badge.append(el("rect", { width: badgeW, height: 18, rx: 9 }), el("text", { x: badgeW / 2, y: 12.8 }));
    badge.lastChild.textContent = kind;
    const title = el("title");
    title.textContent = `${t.name}: ${fmtInt(t.rows)} rows, ${t.columns.length} columns. Double-click to open the table.`;
    const hit = el("rect", { class: "mhead", x: 0, y: 0, width: CARD_W, height: HEAD_H });
    hit.appendChild(title);
    g.append(name, sub, badge, hit);

    const colFont = `13px ${this.fontFamily}`;
    const typeFont = `11px ${this.fontFamily}`;
    const rowIndex = new Map();
    vis.cols.forEach((c, i) => {
      rowIndex.set(c.name, i);
      const linked = this.linked.get(t.name).has(c.name);
      const y = HEAD_H + PAD_Y + i * ROW_H;
      const row = el("g", { class: `mrow${c.is_key_guess ? " key" : ""}${linked ? " linked" : ""}`, "data-t": t.name, "data-c": c.name, transform: `translate(0 ${y})` });
      row.append(el("rect", { class: "mrow-bg", x: 6, y: 0, width: CARD_W - 12, height: ROW_H - 2, rx: 7 }));
      row.append(el_icon(c.class || "text", 14, 3));
      const ty = String(c.type || "").toLowerCase().replace(/\s+/g, " ");
      const tyShort = fit(ty, typeFont, 70);
      const keyW = c.is_key_guess ? 20 : 0;
      const tyW = textWidth(tyShort, typeFont);
      const tt = el("text", { class: "mtype", x: CARD_W - 14 - keyW, y: 15.2 });
      tt.textContent = tyShort;
      const nm = el("text", { class: "mcol", x: 38, y: 15.4 });
      nm.textContent = fit(c.name, c.is_key_guess ? `600 13px ${this.fontFamily}` : colFont, CARD_W - 38 - 14 - keyW - tyW - 10);
      const tip = el("title");
      tip.textContent = `${c.name} (${c.type})${c.is_key_guess ? " · looks like a key" : ""}${linked ? " · used in a relationship" : ""}. Drag onto another table’s column to relate.`;
      row.append(nm, tt, tip);
      if (c.is_key_guess) {
        const k = el("g", { class: "mkey", transform: `translate(${CARD_W - 28} 5)` });
        k.innerHTML = `<path d="${KEY_PATH}"/>`;
        row.append(k);
      }
      g.appendChild(row);
    });
    if (vis.more || (this.expanded.has(t.name) && vis.total > 9)) {
      const y = HEAD_H + PAD_Y + vis.cols.length * ROW_H;
      const more = el("g", { class: "mmore", "data-t": t.name, transform: `translate(0 ${y})` });
      more.append(el("rect", { x: 6, y: 0, width: CARD_W - 12, height: ROW_H - 2, rx: 7 }));
      const tx = el("text", { x: CARD_W / 2, y: 15.4 });
      tx.textContent = vis.more ? `+${vis.more} more` : "Show fewer";
      more.append(tx);
      g.appendChild(more);
    }
    g._rowIndex = rowIndex;
    this.cards.set(t.name, g);
    return g;
  }

  buildEdge(r) {
    const g = el("g", { class: `medge${r.active === false ? " inactive" : ""}`, "data-id": r.id });
    const hit = el("path", { class: "medge-hit", fill: "none" });
    const tip = el("title");
    tip.textContent = `${r.from.table}.${r.from.column} → ${r.to.table}.${r.to.column} · ${r.cardinality.replace(/_/g, " ")} · filters ${r.cross_filter === "both" ? "both ways" : r.to.table + " → " + r.from.table}${r.active === false ? " · inactive" : ""}. Click to edit.`;
    hit.appendChild(tip);
    const line = el("path", { class: "medge-line", fill: "none" });
    const marks = el("path", { class: "medge-mark", fill: "none" });
    const arr1 = el("polygon", { class: "medge-arrow" });
    const arr2 = el("polygon", { class: "medge-arrow" });
    if (r.cross_filter !== "both") arr2.setAttribute("display", "none");
    g.append(hit, line, marks, arr1, arr2);
    g._parts = { hit, line, marks, arr1, arr2 };
    g._rel = r;
    this.edges.set(r.id, g);
    return g;
  }

  rowAnchorY(table, col) {
    const card = this.cards.get(table);
    const p = this.pos.get(table);
    const idx = card?._rowIndex.get(col);
    const vis = this.vis.get(table);
    if (idx === undefined) return p.y + HEAD_H + PAD_Y + (vis.cols.length + 0.5) * ROW_H - 2;
    return p.y + HEAD_H + PAD_Y + idx * ROW_H + (ROW_H - 2) / 2;
  }

  updateEdge(g) {
    const r = g._rel;
    const pa = this.pos.get(r.from.table);
    const pb = this.pos.get(r.to.table);
    if (!pa || !pb) return;
    const ya = this.rowAnchorY(r.from.table, r.from.column);
    const yb = this.rowAnchorY(r.to.table, r.to.column);
    const { a, b, loop } = anchors({ x: pa.x, y: ya }, { x: pb.x, y: yb });
    const c = curve(a, b, loop);
    const { hit, line, marks, arr1, arr2 } = g._parts;
    hit.setAttribute("d", c.d);
    line.setAttribute("d", c.d);
    const fromMany = r.cardinality !== "one_to_one";
    const toMany = r.cardinality === "many_to_many";
    marks.setAttribute("d", (fromMany ? manyMark(a) : oneMark(a)) + (toMany ? manyMark(b) : oneMark(b)));
    // Filter flows from the "one" (to) side towards the "many" (from) side; start is `from`.
    const back = c.angle + Math.PI;
    if (r.cross_filter === "both") {
      const ux = Math.cos(c.angle) * 9;
      const uy = Math.sin(c.angle) * 9;
      arr1.setAttribute("points", arrowPoints(c.mid.x - ux, c.mid.y - uy, c.angle + Math.PI));
      arr2.setAttribute("points", arrowPoints(c.mid.x + ux, c.mid.y + uy, c.angle));
    } else {
      arr1.setAttribute("points", arrowPoints(c.mid.x, c.mid.y, back));
    }
  }

  updateAllEdges() {
    for (const g of this.edges.values()) this.updateEdge(g);
  }

  updateEdgesFor(table) {
    for (const g of this.edges.values()) {
      const r = g._rel;
      if (r.from.table === table || r.to.table === table) this.updateEdge(g);
    }
  }

  setCardPos(name) {
    const p = this.pos.get(name);
    this.cards.get(name)?.setAttribute("transform", `translate(${p.x} ${p.y})`);
  }

  // ---------------------------------------------------------------- focus / selection

  setHover(name) {
    if (this.hoverT === name) return;
    this.hoverT = name;
    this.applyFocus();
  }

  applyFocus() {
    const t = this.hoverT || this.sel.table;
    this.svg.classList.toggle("focus", !!t);
    if (!t) {
      for (const g of this.cards.values()) g.classList.remove("hl");
      for (const g of this.edges.values()) g.classList.remove("hl");
      return;
    }
    const nb = this.adj.get(t) || new Set();
    for (const [n, g] of this.cards) g.classList.toggle("hl", n === t || nb.has(n));
    for (const g of this.edges.values()) g.classList.toggle("hl", g._rel.from.table === t || g._rel.to.table === t);
  }

  applySelection() {
    for (const [n, g] of this.cards) g.classList.toggle("sel", n === this.sel.table);
    for (const [id, g] of this.edges) g.classList.toggle("sel", id === this.sel.rel);
    this.applyFocus();
    if (this.sel.rel) {
      const r = this.edges.get(this.sel.rel)?._rel;
      this.svg.classList.add("rel-sel");
      for (const [n, g] of this.cards) g.classList.toggle("hl", r && (n === r.from.table || n === r.to.table));
    } else this.svg.classList.remove("rel-sel");
  }

  selectTable(name) {
    this.sel = { table: name, rel: null };
    this.closePop();
    this.applySelection();
  }

  selectRel(id, ev) {
    this.sel = { table: null, rel: id };
    this.applySelection();
    if (ev) this.openPop(id, ev);
  }

  clearSelection() {
    this.sel = { table: null, rel: null };
    this.closePop();
    this.applySelection();
  }

  // ---------------------------------------------------------------- viewport

  applyView() {
    const { x, y, k } = this.view;
    this.vp.setAttribute("transform", `translate(${x} ${y}) scale(${k})`);
    this.grid.setAttribute("fill", "url(#mgrid)");
    const pat = this.svg.querySelector("#mgrid");
    pat.setAttribute("patternTransform", `translate(${x} ${y}) scale(${k})`);
    this.svg.classList.toggle("lod", k < 0.5);
    this.svg.classList.toggle("lod2", k < 0.28);
    this.zoomLabel.textContent = `${Math.round(k * 100)}%`;
    this.scheduleMinimap();
  }

  bounds(names) {
    let x0 = Infinity;
    let y0 = Infinity;
    let x1 = -Infinity;
    let y1 = -Infinity;
    for (const n of names || this.pos.keys()) {
      const p = this.pos.get(n);
      if (!p) continue;
      x0 = Math.min(x0, p.x);
      y0 = Math.min(y0, p.y);
      x1 = Math.max(x1, p.x + CARD_W);
      y1 = Math.max(y1, p.y + this.size.get(n));
    }
    return Number.isFinite(x0) ? { x0, y0, x1, y1 } : null;
  }

  fitView(animate = true, names) {
    const b = this.bounds(names);
    const r = this.svg.getBoundingClientRect();
    if (!b || r.width < 10) return;
    const pad = 56;
    const k = clamp(Math.min((r.width - pad * 2) / (b.x1 - b.x0), (r.height - pad * 2) / (b.y1 - b.y0)), MIN_K, 1.15);
    const target = { k, x: r.width / 2 - ((b.x0 + b.x1) / 2) * k, y: r.height / 2 - ((b.y0 + b.y1) / 2) * k };
    this.animateView(target, animate ? 320 : 0);
  }

  animateView(t, ms) {
    cancelAnimationFrame(this.viewAnim);
    if (!ms) {
      Object.assign(this.view, t);
      return this.applyView();
    }
    const s = { ...this.view };
    const t0 = performance.now();
    const step = (now) => {
      const u = Math.min(1, (now - t0) / ms);
      const e = 1 - Math.pow(1 - u, 3);
      this.view = { x: s.x + (t.x - s.x) * e, y: s.y + (t.y - s.y) * e, k: s.k + (t.k - s.k) * e };
      this.applyView();
      if (u < 1) this.viewAnim = requestAnimationFrame(step);
    };
    this.viewAnim = requestAnimationFrame(step);
  }

  zoomAt(cx, cy, factor) {
    const k = clamp(this.view.k * factor, MIN_K, MAX_K);
    const f = k / this.view.k;
    this.view.x = cx - (cx - this.view.x) * f;
    this.view.y = cy - (cy - this.view.y) * f;
    this.view.k = k;
    this.applyView();
  }

  zoomBy(f) {
    const r = this.svg.getBoundingClientRect();
    this.zoomAt(r.width / 2, r.height / 2, f);
  }

  onWheel(e) {
    e.preventDefault();
    cancelAnimationFrame(this.viewAnim);
    const r = this.svg.getBoundingClientRect();
    const dy = e.deltaMode === 1 ? e.deltaY * 16 : e.deltaY;
    const factor = Math.exp((-dy * (e.ctrlKey ? 0.012 : 0.0016)));
    this.zoomAt(e.clientX - r.left, e.clientY - r.top, factor);
  }

  toWorld(e) {
    const r = this.svg.getBoundingClientRect();
    return { x: (e.clientX - r.left - this.view.x) / this.view.k, y: (e.clientY - r.top - this.view.y) / this.view.k };
  }

  jumpTo(name, { flash = true } = {}) {
    const p = this.pos.get(name);
    if (!p) return;
    this.selectTable(name);
    const r = this.svg.getBoundingClientRect();
    const k = clamp(Math.max(this.view.k, 0.85), MIN_K, 1.2);
    const cy = p.y + this.size.get(name) / 2;
    this.animateView({ k, x: r.width / 2 - (p.x + CARD_W / 2) * k, y: r.height / 2 - cy * k }, 360);
    if (flash) {
      const g = this.cards.get(name);
      g.classList.remove("flash");
      void g.getBoundingClientRect();
      g.classList.add("flash");
    }
  }

  /** Called by app.js ("Show in model"). */
  async showTable(name) {
    if (!this.loaded) await this.activate();
    const t = this.model.tables.find((x) => x.name.toLowerCase() === String(name).toLowerCase());
    if (t) setTimeout(() => this.jumpTo(t.name), 60);
  }

  // ---------------------------------------------------------------- pointer interaction

  onPointerDown(e) {
    if (e.button !== 0 && e.pointerType === "mouse") return;
    this.closePop();
    const t = e.target;
    const more = t.closest?.(".mmore");
    const row = t.closest?.(".mrow");
    const head = t.closest?.(".mhead");
    const edge = t.closest?.(".medge");
    if (more) {
      const name = more.dataset.t;
      this.expanded.has(name) ? this.expanded.delete(name) : this.expanded.add(name);
      this.ingest();
      this.render();
      e.preventDefault();
      return;
    }
    if (edge) return; // handled on click
    cancelAnimationFrame(this.viewAnim);
    const start = { x: e.clientX, y: e.clientY };
    if (head) {
      const name = head.closest(".mcard").dataset.t;
      const w = this.toWorld(e);
      const p = this.pos.get(name);
      this.drag = { type: "card", name, start, off: { x: w.x - p.x, y: w.y - p.y }, moved: false, id: e.pointerId };
      this.svg.setPointerCapture(e.pointerId);
      this.selectTable(name);
      this.svg.classList.add("dragging");
    } else if (row) {
      this.drag = { type: "link", t: row.dataset.t, c: row.dataset.c, start, moved: false, id: e.pointerId, row };
      this.svg.setPointerCapture(e.pointerId);
    } else {
      this.drag = { type: "pan", start, vx: this.view.x, vy: this.view.y, moved: false, id: e.pointerId };
      this.svg.setPointerCapture(e.pointerId);
      this.svg.classList.add("panning");
    }
  }

  onPointerMove(e) {
    const d = this.drag;
    if (!d || d.id !== e.pointerId) return;
    const dx = e.clientX - d.start.x;
    const dy = e.clientY - d.start.y;
    if (!d.moved && Math.hypot(dx, dy) < 4) return;
    if (!d.moved) {
      d.moved = true;
      if (d.type === "link") {
        this.svg.classList.add("linking");
        d.row.classList.add("link-src");
      }
    }
    if (d.type === "pan") {
      this.view.x = d.vx + dx;
      this.view.y = d.vy + dy;
      this.scheduleApply();
    } else if (d.type === "card") {
      const w = this.toWorld(e);
      const p = this.pos.get(d.name);
      p.x = Math.round(w.x - d.off.x);
      p.y = Math.round(w.y - d.off.y);
      this.dirty.add(d.name);
      this.scheduleMove(d.name);
    } else if (d.type === "link") {
      d.pt = this.toWorld(e);
      d.client = { x: e.clientX, y: e.clientY };
      this.scheduleLinkDraw();
    }
  }

  scheduleApply() {
    if (this.applyRaf) return;
    this.applyRaf = requestAnimationFrame(() => {
      this.applyRaf = 0;
      this.applyView();
    });
  }

  scheduleMove(name) {
    this.moving = name;
    if (this.moveRaf) return;
    this.moveRaf = requestAnimationFrame(() => {
      this.moveRaf = 0;
      const n = this.moving;
      this.setCardPos(n);
      this.updateEdgesFor(n);
      this.scheduleMinimap();
    });
  }

  scheduleLinkDraw() {
    if (this.linkRaf) return;
    this.linkRaf = requestAnimationFrame(() => {
      this.linkRaf = 0;
      this.drawLink();
    });
  }

  drawLink() {
    const d = this.drag;
    if (!d || d.type !== "link" || !d.pt) return;
    const p = this.pos.get(d.t);
    const y = this.rowAnchorY(d.t, d.c);
    const side = d.pt.x >= p.x + CARD_W / 2 ? 1 : -1;
    const a = { x: p.x + (side > 0 ? CARD_W : 0), y, s: side };
    const q = { x: d.pt.x, y: d.pt.y, s: -side };
    const c = curve(a, q, false);
    this.gTemp.innerHTML = "";
    this.gTemp.append(el("path", { class: "m-link", d: c.d, fill: "none" }), el("circle", { class: "m-link-dot", cx: q.x, cy: q.y, r: 4 }));
    const under = document.elementFromPoint(d.client.x, d.client.y)?.closest?.(".mrow");
    const ok = under && under.dataset.t !== d.t ? under : null;
    if (this.dropRow !== ok) {
      this.dropRow?.classList.remove("drop-ok");
      ok?.classList.add("drop-ok");
      this.dropRow = ok;
    }
    this.svg.classList.toggle("can-drop", !!ok);
  }

  onPointerUp(e, cancelled = false) {
    const d = this.drag;
    if (!d || d.id !== e.pointerId) return;
    this.drag = null;
    try {
      this.svg.releasePointerCapture(e.pointerId);
    } catch (_) {}
    this.svg.classList.remove("dragging", "panning", "linking", "can-drop");
    this.gTemp.innerHTML = "";
    d.row?.classList.remove("link-src");
    this.dropRow?.classList.remove("drop-ok");
    const target = this.dropRow;
    this.dropRow = null;
    if (d.type === "link") {
      if (d.moved && !cancelled) {
        const under = document.elementFromPoint(e.clientX, e.clientY)?.closest?.(".mrow") || target;
        if (under && under.dataset.t !== d.t) {
          this.openRelDialog({ from: { table: d.t, column: d.c }, to: { table: under.dataset.t, column: under.dataset.c } });
        }
      } else if (!d.moved) this.selectTable(d.t);
    } else if (d.type === "card") {
      if (d.moved) this.queueSave();
      this.setHover(this.hoverT);
    } else if (d.type === "pan" && !d.moved) {
      this.clearSelection();
    }
  }

  // edge clicks (click is not preceded by a drag since edges never start one)
  installEdgeClicks() {
    this.gEdges.addEventListener("click", (e) => {
      const g = e.target.closest?.(".medge");
      if (g) this.selectRel(g.dataset.id, e);
    });
  }

  // ---------------------------------------------------------------- keyboard

  onKey(e) {
    if (isTyping(e) || e.metaKey || e.ctrlKey || e.altKey) return;
    if (e.key === "Delete" || e.key === "Backspace") {
      if (this.sel.rel) {
        e.preventDefault();
        this.deleteRel(this.sel.rel);
      }
    } else if (e.key.startsWith("Arrow") && this.sel.table) {
      e.preventDefault();
      const step = e.shiftKey ? 40 : 10;
      const p = this.pos.get(this.sel.table);
      if (e.key === "ArrowLeft") p.x -= step;
      if (e.key === "ArrowRight") p.x += step;
      if (e.key === "ArrowUp") p.y -= step;
      if (e.key === "ArrowDown") p.y += step;
      this.dirty.add(this.sel.table);
      this.scheduleMove(this.sel.table);
      this.queueSave();
    } else if (e.key === "f" || e.key === "F") {
      e.preventDefault();
      this.fitView(true, this.sel.table ? [this.sel.table, ...(this.adj.get(this.sel.table) || [])] : null);
    } else if (e.key === "Escape") {
      this.clearSelection();
      this.side.hidden = true;
    } else if (e.key === "/") {
      e.preventDefault();
      this.search.focus();
    } else if (e.key === "+" || e.key === "=") this.zoomBy(1.2);
    else if (e.key === "-") this.zoomBy(1 / 1.2);
  }

  // ---------------------------------------------------------------- persistence of layout

  queueSave() {
    clearTimeout(this.saveTimer);
    this.saveTimer = setTimeout(() => this.flushLayout(), 350);
  }

  async flushLayout() {
    if (!this.dirty.size) return;
    const body = {};
    for (const n of this.dirty) {
      const p = this.pos.get(n);
      if (p) body[n] = { x: Math.round(p.x), y: Math.round(p.y) };
    }
    const names = [...this.dirty];
    this.dirty.clear();
    try {
      const res = await apiFetch("/api/model/layout", { method: "PUT", body: JSON.stringify({ layout: body }) });
      this.model.layout = res.layout || this.model.layout;
      this.layoutSaved = (this.layoutSaved || 0) + 1;
    } catch (err) {
      if (err.code !== "read_only") toast(`Could not save the layout: ${err.message}`, "error");
      names.length = 0;
    }
  }

  runAutoLayout() {
    const nodes = this.model.tables.map((t) => ({ name: t.name, h: this.size.get(t.name) }));
    const edges = this.model.relationships.filter((r) => !r.broken).map((r) => ({ from: r.from.table, to: r.to.table }));
    const target = autoLayout(nodes, edges);
    const from = new Map([...this.pos].map(([n, p]) => [n, { ...p }]));
    const t0 = performance.now();
    const ms = 480;
    const step = (now) => {
      const u = Math.min(1, (now - t0) / ms);
      const e = 1 - Math.pow(1 - u, 3);
      for (const [n, t] of Object.entries(target)) {
        const s = from.get(n) || t;
        const p = this.pos.get(n);
        p.x = s.x + (t.x - s.x) * e;
        p.y = s.y + (t.y - s.y) * e;
        this.setCardPos(n);
      }
      this.updateAllEdges();
      this.scheduleMinimap();
      if (u < 1) requestAnimationFrame(step);
      else {
        for (const [n, t] of Object.entries(target)) {
          this.pos.set(n, { x: Math.round(t.x), y: Math.round(t.y) });
          this.dirty.add(n);
        }
        this.setAllCardPos();
        this.queueSave();
        this.fitView(true);
      }
    };
    requestAnimationFrame(step);
  }

  setAllCardPos() {
    for (const n of this.cards.keys()) this.setCardPos(n);
    this.updateAllEdges();
  }

  // ---------------------------------------------------------------- minimap

  scheduleMinimap() {
    if (this.mmRaf) return;
    this.mmRaf = requestAnimationFrame(() => {
      this.mmRaf = 0;
      this.drawMinimap();
    });
  }

  drawMinimap() {
    const b = this.bounds();
    this.mmWrap.hidden = !b;
    if (!b) return;
    const sr = this.svg.getBoundingClientRect();
    const v = this.view;
    const vx0 = -v.x / v.k;
    const vy0 = -v.y / v.k;
    const vx1 = vx0 + sr.width / v.k;
    const vy1 = vy0 + sr.height / v.k;
    const X0 = Math.min(b.x0, vx0);
    const Y0 = Math.min(b.y0, vy0);
    const X1 = Math.max(b.x1, vx1);
    const Y1 = Math.max(b.y1, vy1);
    const s = Math.min(164 / (X1 - X0), 104 / (Y1 - Y0));
    const ox = (180 - (X1 - X0) * s) / 2 - X0 * s;
    const oy = (120 - (Y1 - Y0) * s) / 2 - Y0 * s;
    this.mmT = { s, ox, oy };
    let html = "";
    for (const [n, p] of this.pos) {
      html += `<rect class="mm-card${this.sel.table === n ? " sel" : ""}" x="${(p.x * s + ox).toFixed(1)}" y="${(p.y * s + oy).toFixed(1)}" width="${Math.max(2, CARD_W * s).toFixed(1)}" height="${Math.max(2, this.size.get(n) * s).toFixed(1)}" rx="1.5"/>`;
    }
    html += `<rect class="mm-view" x="${(vx0 * s + ox).toFixed(1)}" y="${(vy0 * s + oy).toFixed(1)}" width="${((vx1 - vx0) * s).toFixed(1)}" height="${((vy1 - vy0) * s).toFixed(1)}" rx="2"/>`;
    this.mm.innerHTML = html;
  }

  // ---------------------------------------------------------------- search

  renderSearch() {
    const q = this.search.value.trim().toLowerCase();
    this.results.innerHTML = "";
    if (!q) {
      this.results.hidden = true;
      return;
    }
    const hits = [];
    for (const t of this.model.tables) {
      if (t.name.toLowerCase().includes(q)) hits.push({ t: t.name, label: t.name, sub: `${t.kind} · ${fmtInt(t.rows)} rows`, rank: t.name.toLowerCase().startsWith(q) ? 0 : 1 });
    }
    for (const t of this.model.tables) {
      for (const c of t.columns) {
        if (c.name.toLowerCase().includes(q)) hits.push({ t: t.name, label: c.name, sub: `column in ${t.name}`, rank: 2 });
      }
    }
    hits.sort((a, b) => a.rank - b.rank);
    for (const hit of hits.slice(0, 8)) {
      const b = h("button", "m-result");
      b.type = "button";
      b.append(h("span", "m-result-name", hit.label), h("span", "m-result-sub", hit.sub));
      b.addEventListener("click", () => {
        this.results.hidden = true;
        this.search.value = "";
        this.jumpTo(hit.t);
        this.stage.focus({ preventScroll: true });
      });
      this.results.appendChild(b);
    }
    if (!hits.length) this.results.appendChild(h("div", "m-result-none", "No matching tables or columns"));
    this.results.hidden = false;
  }

  // ---------------------------------------------------------------- relationship popover / dialog

  openPop(id, ev) {
    const r = this.edges.get(id)?._rel;
    if (!r) return;
    const sr = this.stage.getBoundingClientRect();
    this.pop.innerHTML = "";
    this.pop.append(
      h("div", "m-pop-title", `${r.from.table}.${r.from.column}`),
      h("div", "m-pop-sub", `→ ${r.to.table}.${r.to.column}`),
      h("div", "m-pop-meta", `${r.cardinality.replace(/_/g, " ")} · ${r.cross_filter === "both" ? "filters both ways" : "single direction"}${r.active === false ? " · inactive" : ""}`),
    );
    const row = h("div", "m-pop-actions");
    const edit = h("button", "btn btn-secondary btn-sm", "Edit…");
    const tog = h("button", "btn btn-secondary btn-sm", r.active === false ? "Activate" : "Deactivate");
    const del = h("button", "btn btn-ghost btn-sm m-danger", "Delete");
    for (const b of [edit, tog, del]) b.type = "button";
    edit.addEventListener("click", () => (this.closePop(), this.openRelDialog({ from: r.from, to: r.to, existing: r })));
    tog.addEventListener("click", async () => {
      this.closePop();
      try {
        await apiFetch(`/api/model/relationships/${encodeURIComponent(r.id)}`, { method: "PATCH", body: JSON.stringify({ active: r.active === false }) });
        await this.load();
      } catch (err) {
        toast(err.message, "error");
      }
    });
    del.addEventListener("click", () => this.deleteRel(r.id));
    row.append(edit, tog, del);
    this.pop.append(row);
    this.pop.hidden = false;
    const w = 232;
    this.pop.style.left = `${clamp(ev.clientX - sr.left + 12, 8, sr.width - w - 8)}px`;
    this.pop.style.top = `${clamp(ev.clientY - sr.top + 12, 8, sr.height - 150)}px`;
  }

  closePop() {
    this.pop.hidden = true;
  }

  async deleteRel(id) {
    const r = this.model.relationships.find((x) => x.id === id);
    if (!r) return;
    this.closePop();
    try {
      await apiFetch(`/api/model/relationships/${encodeURIComponent(id)}`, { method: "DELETE" });
    } catch (err) {
      return toast(err.message, "error");
    }
    this.sel.rel = null;
    await this.load();
    undoToast(`Removed ${r.from.table} → ${r.to.table}`, async () => {
      await apiFetch("/api/model/relationships", {
        method: "POST",
        body: JSON.stringify({ from: r.from, to: r.to, cardinality: r.cardinality, cross_filter: r.cross_filter, active: r.active, detected: r.detected }),
      });
      await this.load();
    });
  }

  /** Dialog for creating (drag-to-relate) or editing a relationship. */
  async openRelDialog({ from, to, existing = null }) {
    const dlg = document.createElement("dialog");
    dlg.className = "modal-dialog m-dialog";
    dlg.setAttribute("aria-label", existing ? "Edit relationship" : "New relationship");
    dlg.id = "model-rel-dialog";
    const st = {
      from: { ...from },
      to: { ...to },
      cardinality: existing?.cardinality || "many_to_one",
      cross_filter: existing?.cross_filter || "single",
      active: existing ? existing.active !== false : true,
      analysis: null,
      loading: true,
      error: null,
    };
    const body = h("div", "m-dlg");
    dlg.appendChild(body);
    const draw = () => {
      body.innerHTML = "";
      body.append(h("h2", "m-dlg-title", existing ? "Edit relationship" : "New relationship"));
      const ends = h("div", "m-dlg-ends");
      const chip = (e) => {
        const c = h("div", "m-end");
        c.append(h("span", "m-end-table", e.table), h("span", "m-end-col", e.column));
        return c;
      };
      const swap = h("button", "m-swap", "⇄");
      swap.type = "button";
      swap.title = "Swap the two sides";
      swap.setAttribute("aria-label", "Swap the two sides");
      swap.addEventListener("click", () => {
        [st.from, st.to] = [st.to, st.from];
        analyse();
      });
      ends.append(chip(st.from), h("span", "m-arrow", "→"), chip(st.to), swap);
      body.append(ends);

      const a = h("div", "m-analysis");
      if (st.loading) a.append(h("div", "muted", "Checking your data…"));
      else if (st.error) a.append(h("div", "m-warn", st.error));
      else if (st.analysis) {
        const an = st.analysis;
        const rowEl = (k, v, cls) => {
          const r = h("div", "m-arow");
          r.append(h("span", "m-ak", k), h("span", `m-av ${cls || ""}`, v));
          return r;
        };
        a.append(
          rowEl("Detected", an.detected_cardinality.replace(/_/g, " ")),
          rowEl("Keys", `${fmtInt(an.from_rows)} rows → ${fmtInt(an.from_distinct)} distinct in ${st.from.table}; ${fmtInt(an.to_distinct)} distinct in ${st.to.table}`),
          rowEl("Orphans", an.orphans ? `${fmtInt(an.orphans)} row${an.orphans === 1 ? "" : "s"} in ${st.from.table} without a match` : "None, every key matches", an.orphans ? "bad" : "good"),
        );
        for (const w of an.warnings || []) if (!/key with no match/.test(w)) a.append(h("div", "m-warn", w));
      }
      body.append(a);

      const form = h("div", "m-form");
      const cardSel = h("select", "select select-sm");
      cardSel.id = "model-rel-card";
      for (const [v, l] of [["many_to_one", "Many to one (*:1)"], ["one_to_one", "One to one (1:1)"], ["many_to_many", "Many to many (*:*)"]]) {
        const o = h("option", "", l);
        o.value = v;
        o.selected = st.cardinality === v;
        cardSel.append(o);
      }
      cardSel.addEventListener("change", () => (st.cardinality = cardSel.value));
      const seg = h("div", "m-seg");
      seg.setAttribute("role", "radiogroup");
      seg.setAttribute("aria-label", "Filter direction");
      for (const [v, l] of [["single", `Single: ${st.to.table} filters ${st.from.table}`], ["both", "Both directions"]]) {
        const b = h("button", `m-seg-btn${st.cross_filter === v ? " on" : ""}`, l);
        b.type = "button";
        b.setAttribute("role", "radio");
        b.setAttribute("aria-checked", String(st.cross_filter === v));
        b.dataset.v = v;
        b.addEventListener("click", () => {
          st.cross_filter = v;
          draw();
        });
        seg.append(b);
      }
      const act = h("label", "m-switch");
      const cb = h("input");
      cb.type = "checkbox";
      cb.id = "model-rel-active";
      cb.checked = st.active;
      cb.addEventListener("change", () => (st.active = cb.checked));
      act.append(cb, h("span", "m-switch-track"), h("span", "m-switch-label", "Active (only one active path between two tables)"));
      const f = (label, ctl) => {
        const r = h("div", "m-field");
        r.append(h("span", "m-flabel", label), ctl);
        return r;
      };
      form.append(f("Cardinality", cardSel), f("Cross-filter direction", seg), act);
      body.append(form);

      const foot = h("div", "m-dlg-foot");
      if (existing) {
        const del = h("button", "btn btn-ghost btn-sm m-danger", "Delete");
        del.type = "button";
        del.addEventListener("click", () => (dlg.close(), this.deleteRel(existing.id)));
        foot.append(del);
      }
      foot.append(h("span", "m-spacer"));
      const cancel = h("button", "btn btn-secondary", "Cancel");
      cancel.type = "button";
      cancel.addEventListener("click", () => dlg.close());
      const ok = h("button", "btn btn-primary", existing ? "Save" : "Create relationship");
      ok.type = "button";
      ok.id = "model-rel-save";
      ok.disabled = st.loading || !!st.error;
      ok.addEventListener("click", async () => {
        ok.disabled = true;
        try {
          if (existing) {
            await apiFetch(`/api/model/relationships/${encodeURIComponent(existing.id)}`, {
              method: "PATCH",
              body: JSON.stringify({ cardinality: st.cardinality, cross_filter: st.cross_filter, active: st.active }),
            });
          } else {
            const res = await apiFetch("/api/model/relationships", {
              method: "POST",
              body: JSON.stringify({ from: st.from, to: st.to, cardinality: st.cardinality, cross_filter: st.cross_filter, active: st.active }),
            });
            this.pendingSelect = res.relationship.id;
            undoToast(`Related ${st.from.table} → ${st.to.table}`, async () => {
              await apiFetch(`/api/model/relationships/${encodeURIComponent(res.relationship.id)}`, { method: "DELETE" });
              await this.load();
            });
          }
          dlg.close();
          await this.load();
          if (this.pendingSelect) (this.selectRel(this.pendingSelect), (this.pendingSelect = null));
          this.prefetchSuggestions();
        } catch (err) {
          toast(err.message, "error");
          ok.disabled = false;
        }
      });
      foot.append(cancel, ok);
      body.append(foot);
    };
    const analyse = async () => {
      st.loading = true;
      st.error = null;
      draw();
      try {
        const res = await apiFetch("/api/model/relationships", {
          method: "POST",
          body: JSON.stringify({ from: st.from, to: st.to, dry_run: true, ...(existing ? { cardinality: existing.cardinality } : {}) }),
        });
        if (res.exists && !existing) {
          dlg.close();
          const ex = this.model.relationships.find((r) => r.from.table === res.relationship.from.table && r.to.table === res.relationship.to.table && r.from.column === res.relationship.from.column && r.to.column === res.relationship.to.column);
          toast("Those columns are already related");
          if (ex) this.openRelDialog({ from: ex.from, to: ex.to, existing: ex });
          return;
        }
        st.analysis = res.analysis;
        st.from = res.relationship.from;
        st.to = res.relationship.to;
        if (!existing) {
          st.cardinality = res.analysis.detected_cardinality === "one_to_many" ? "many_to_one" : res.analysis.detected_cardinality;
          st.active = res.relationship.active;
        }
      } catch (err) {
        st.error = err.message;
      }
      st.loading = false;
      draw();
    };
    dlg.addEventListener("close", () => dlg.remove());
    dlg.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && e.target.tagName !== "BUTTON" && e.target.tagName !== "SELECT") {
        e.preventDefault();
        dlg.querySelector("#model-rel-save")?.click();
      }
    });
    document.body.appendChild(dlg);
    dlg.showModal();
    analyse();
  }

  // ---------------------------------------------------------------- suggestions

  rejectedKey(s) {
    const r = s.relationship;
    return `${r.from.table}.${r.from.column}>${r.to.table}.${r.to.column}`;
  }

  rejected() {
    try {
      return new Set(JSON.parse(localStorage.getItem("kalq-model-rejected") || "[]"));
    } catch (_) {
      return new Set();
    }
  }

  saveRejected(set) {
    try {
      localStorage.setItem("kalq-model-rejected", JSON.stringify([...set]));
    } catch (_) {}
  }

  async prefetchSuggestions() {
    try {
      await this.loadSuggestions();
    } catch (_) {}
  }

  async loadSuggestions() {
    const res = await apiFetch("/api/model/suggest");
    const rej = this.rejected();
    this.suggestions = (res.suggestions || []).filter((s) => !rej.has(this.rejectedKey(s)));
    this.suggestBtn.textContent = this.suggestions.length ? `Suggest relationships (${this.suggestions.length})` : "Suggest relationships";
    if (!this.side.hidden) this.renderSuggestions();
  }

  async toggleSuggestions(force) {
    const open = force === undefined ? this.side.hidden : force;
    this.side.hidden = !open;
    if (!open) return;
    this.renderSuggestions(true);
    try {
      await this.loadSuggestions();
    } catch (err) {
      toast(err.message, "error");
    }
    this.renderSuggestions();
  }

  renderSuggestions(loading = false) {
    const s = this.side;
    s.innerHTML = "";
    const head = h("div", "m-side-head");
    const close = h("button", "m-x", "×");
    close.type = "button";
    close.setAttribute("aria-label", "Close suggestions");
    close.addEventListener("click", () => (s.hidden = true));
    head.append(h("h2", "", "Suggested relationships"), close);
    s.append(head);
    if (loading && !this.suggestions.length) {
      s.append(h("div", "m-side-empty muted", "Looking for matching keys…"));
      return;
    }
    if (!this.suggestions.length) {
      const e = h("div", "m-side-empty");
      e.append(h("strong", "", "No suggestions"), h("span", "muted", "Nothing else looks related. Drag one column onto another to relate tables yourself."));
      s.append(e);
      return;
    }
    const list = h("div", "m-sugg-list");
    for (const sg of this.suggestions) {
      const r = sg.relationship;
      const card = h("div", "m-sugg");
      card.dataset.key = this.rejectedKey(sg);
      const pct = Math.round(sg.confidence * 100);
      const top = h("div", "m-sugg-top");
      top.append(h("span", `m-conf ${pct >= 90 ? "hi" : pct >= 75 ? "mid" : "lo"}`, `${pct}%`), h("span", "m-sugg-card", r.cardinality.replace(/_/g, " ")));
      const pair = h("div", "m-sugg-pair");
      pair.append(h("span", "", `${r.from.table}.${r.from.column}`), h("span", "m-arrow", "→"), h("span", "", `${r.to.table}.${r.to.column}`));
      const reason = h("div", "m-sugg-reason muted", sg.reason);
      const acts = h("div", "m-sugg-actions");
      const acc = h("button", "btn btn-primary btn-sm m-accept", "Accept");
      const rej = h("button", "btn btn-ghost btn-sm m-reject", "Reject");
      acc.type = rej.type = "button";
      acc.addEventListener("click", () => this.acceptSuggestion(sg));
      rej.addEventListener("click", () => {
        const set = this.rejected();
        set.add(this.rejectedKey(sg));
        this.saveRejected(set);
        this.suggestions = this.suggestions.filter((x) => x !== sg);
        this.suggestBtn.textContent = this.suggestions.length ? `Suggest relationships (${this.suggestions.length})` : "Suggest relationships";
        this.renderSuggestions();
      });
      acts.append(acc, rej);
      card.append(top, pair, reason, acts);
      card.addEventListener("mouseenter", () => this.peek([r.from.table, r.to.table]));
      card.addEventListener("mouseleave", () => this.peek(null));
      list.append(card);
    }
    s.append(list);
    const foot = h("div", "m-side-foot");
    const lab = h("label", "m-thresh");
    const val = h("span", "m-thresh-val", `${this.threshold ?? 90}%`);
    const range = h("input");
    range.type = "range";
    range.min = "50";
    range.max = "99";
    range.value = String(this.threshold ?? 90);
    range.setAttribute("aria-label", "Confidence threshold");
    const all = h("button", "btn btn-secondary btn-sm", "");
    all.id = "model-accept-all";
    all.type = "button";
    const refresh = () => {
      this.threshold = Number(range.value);
      val.textContent = `${range.value}%`;
      const n = this.suggestions.filter((x) => x.confidence * 100 >= this.threshold).length;
      all.textContent = `Accept all ≥ ${range.value}% (${n})`;
      all.disabled = !n;
    };
    range.addEventListener("input", refresh);
    all.addEventListener("click", async () => {
      all.disabled = true;
      const picks = this.suggestions.filter((x) => x.confidence * 100 >= this.threshold);
      let ok = 0;
      for (const p of picks) {
        try {
          await apiFetch("/api/model/relationships", { method: "POST", body: JSON.stringify({ ...p.relationship, detected: true }) });
          ok++;
        } catch (err) {
          toast(`${p.relationship.from.table} → ${p.relationship.to.table}: ${err.message}`, "error");
        }
      }
      if (ok) toast(`Added ${ok} relationship${ok === 1 ? "" : "s"}`);
      await this.load();
      await this.toggleSuggestions(true);
    });
    lab.append(h("span", "", "Confidence at least"), range, val);
    refresh();
    foot.append(lab, all);
    s.append(foot);
  }

  peek(names) {
    for (const [n, g] of this.cards) g.classList.toggle("peek", !!names && names.includes(n));
  }

  async acceptSuggestion(sg) {
    try {
      const res = await apiFetch("/api/model/relationships", { method: "POST", body: JSON.stringify({ ...sg.relationship, detected: true }) });
      await this.load();
      await this.loadSuggestions();
      this.selectRel(res.relationship.id);
      const rid = res.relationship.id;
      undoToast(`Related ${sg.relationship.from.table} → ${sg.relationship.to.table}`, async () => {
        await apiFetch(`/api/model/relationships/${encodeURIComponent(rid)}`, { method: "DELETE" });
        await this.load();
        await this.loadSuggestions();
      });
    } catch (err) {
      toast(err.message, "error");
    }
  }

  // ---------------------------------------------------------------- export

  openExportMenu() {
    document.querySelector(".m-menu")?.remove();
    const r = this.exportBtn.getBoundingClientRect();
    const menu = h("div", "m-menu");
    menu.setAttribute("role", "menu");
    menu.style.top = `${r.bottom + 6}px`;
    menu.style.right = `${window.innerWidth - r.right}px`;
    const item = (label, fn, id) => {
      const b = h("button", "dropdown-item", label);
      b.type = "button";
      b.id = id;
      b.setAttribute("role", "menuitem");
      b.addEventListener("click", () => {
        menu.remove();
        Promise.resolve(fn()).catch((err) => toast(err.message, "error"));
      });
      menu.append(b);
    };
    item("Save diagram as SVG", () => this.exportSvg(), "model-export-svg");
    item("Save diagram as PNG", () => this.exportPng(), "model-export-png");
    item("Copy as Mermaid", () => this.copyMermaid(), "model-export-mermaid");
    document.body.appendChild(menu);
    const close = (e) => {
      if (!menu.contains(e.target)) {
        menu.remove();
        document.removeEventListener("pointerdown", close, true);
      }
    };
    setTimeout(() => document.addEventListener("pointerdown", close, true), 0);
    menu.querySelector("button")?.focus();
  }

  /** Standalone SVG of the whole diagram with computed styles inlined. */
  buildExportSvg() {
    const b = this.bounds();
    if (!b) throw new Error("Nothing to export yet");
    const m = 40;
    const W = Math.ceil(b.x1 - b.x0 + m * 2);
    const H = Math.ceil(b.y1 - b.y0 + m * 2);
    const props = ["fill", "stroke", "stroke-width", "stroke-dasharray", "stroke-linecap", "stroke-linejoin", "opacity", "fill-opacity", "font-family", "font-size", "font-weight", "text-anchor", "letter-spacing", "display"];
    const bg = getComputedStyle(this.stage).backgroundColor;
    const clone = (src) => {
      const out = src.cloneNode(false);
      const cs = getComputedStyle(src);
      let style = "";
      for (const p of props) {
        const v = cs.getPropertyValue(p);
        if (v) style += `${p}:${v};`;
      }
      out.removeAttribute("class");
      out.setAttribute("style", style);
      for (const c of src.childNodes) {
        if (c.nodeType === 1) {
          if (/^(title)$/i.test(c.tagName)) continue;
          if (c.classList?.contains("medge-hit") || c.classList?.contains("mhead")) continue;
          out.appendChild(clone(c));
        } else out.appendChild(c.cloneNode(true));
      }
      return out;
    };
    const svg = el("svg", { xmlns: SVGNS, width: W, height: H, viewBox: `0 0 ${W} ${H}` });
    svg.appendChild(el("rect", { width: W, height: H, fill: bg }));
    const g = el("g", { transform: `translate(${m - b.x0} ${m - b.y0})` });
    const savedFocus = this.svg.className.baseVal;
    this.svg.classList.remove("focus", "lod", "lod2", "rel-sel");
    g.appendChild(clone(this.gEdges));
    g.appendChild(clone(this.gCards));
    this.svg.setAttribute("class", savedFocus);
    svg.appendChild(g);
    return { svg, W, H };
  }

  download(blob, name) {
    const a = document.createElement("a");
    a.href = URL.createObjectURL(blob);
    a.download = name;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(a.href), 2000);
  }

  async exportSvg() {
    const { svg } = this.buildExportSvg();
    const text = '<?xml version="1.0" encoding="UTF-8"?>\n' + new XMLSerializer().serializeToString(svg);
    this.download(new Blob([text], { type: "image/svg+xml" }), "data-model.svg");
    toast("Saved data-model.svg");
  }

  async exportPng() {
    const { svg, W, H } = this.buildExportSvg();
    const text = new XMLSerializer().serializeToString(svg);
    const url = URL.createObjectURL(new Blob([text], { type: "image/svg+xml;charset=utf-8" }));
    const img = new Image();
    await new Promise((res, rej) => {
      img.onload = res;
      img.onerror = () => rej(new Error("Could not render the diagram to PNG"));
      img.src = url;
    });
    const scale = Math.min(2, 8000 / Math.max(W, H));
    const canvas = document.createElement("canvas");
    canvas.width = Math.round(W * scale);
    canvas.height = Math.round(H * scale);
    const ctx = canvas.getContext("2d");
    ctx.scale(scale, scale);
    ctx.drawImage(img, 0, 0, W, H);
    URL.revokeObjectURL(url);
    const blob = await new Promise((res) => canvas.toBlob(res, "image/png"));
    if (!blob) throw new Error("PNG export failed");
    this.download(blob, "data-model.png");
    toast("Saved data-model.png");
  }

  async copyMermaid() {
    const text = toMermaid(this.model);
    try {
      await navigator.clipboard.writeText(text);
    } catch (_) {
      const ta = document.createElement("textarea");
      ta.value = text;
      ta.style.position = "fixed";
      ta.style.opacity = "0";
      document.body.appendChild(ta);
      ta.select();
      document.execCommand("copy");
      ta.remove();
    }
    this.lastMermaid = text;
    toast("Mermaid diagram copied");
  }
}

/** Small context menu used for the sidebar table list ("Show in model"). */
export function openContextMenu(x, y, items) {
  document.querySelector(".m-menu")?.remove();
  const menu = h("div", "m-menu");
  menu.setAttribute("role", "menu");
  for (const it of items) {
    const b = h("button", "dropdown-item", it.label);
    b.type = "button";
    b.setAttribute("role", "menuitem");
    if (it.id) b.id = it.id;
    b.addEventListener("click", () => {
      menu.remove();
      it.run();
    });
    menu.append(b);
  }
  document.body.appendChild(menu);
  const r = menu.getBoundingClientRect();
  menu.style.left = `${Math.min(x, window.innerWidth - r.width - 8)}px`;
  menu.style.top = `${Math.min(y, window.innerHeight - r.height - 8)}px`;
  const close = (e) => {
    if (e.type === "keydown" && e.key !== "Escape") return;
    if (e.type === "pointerdown" && menu.contains(e.target)) return;
    menu.remove();
    document.removeEventListener("pointerdown", close, true);
    document.removeEventListener("keydown", close, true);
  };
  setTimeout(() => {
    document.addEventListener("pointerdown", close, true);
    document.addEventListener("keydown", close, true);
  }, 0);
  menu.querySelector("button")?.focus();
}
