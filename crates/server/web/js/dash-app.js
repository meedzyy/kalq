// Dashboard v2 controller: list, pages, filter bar, cross-filtering, edit mode, rendering pipeline.

import { apiDownload, apiFetch, debounce, isDarkTheme, toast } from "./api.js";
import { confirmDialog, undoToast } from "./ui.js";
import { openPopover } from "./popover.js";
import { GridCanvas, compact, nextFreeSpot } from "./dash-grid.js";
import { TileView, tileLabel } from "./dash-tiles.js";
import { buildWidget, h, isActive, summarize } from "./dash-filters.js";
import { MODE_INFO, interactionMode, isSource, isTarget, modesFor, setInteraction } from "./dash-interact.js";
import { core, ensureStyles, ui } from "./dash-shared.js";
import { renderMarkdown } from "./dash-md.js";
import { hideTimeline, polishOption } from "./chart-fix.js";

const LS_LAST = "kalq-dash-last";
const lsGet = (k) => {
  try {
    return localStorage.getItem(k);
  } catch (_) {
    return null;
  }
};
const lsSet = (k, v) => {
  try {
    if (v === null) localStorage.removeItem(k);
    else localStorage.setItem(k, v);
  } catch (_) {}
};

const SIZES = { chart: [6, 4], map: [8, 6], kpi: [3, 2], text: [4, 2], table: [6, 4], slicer: [3, 4], rank: [4, 6], gallery: [12, 7] };
/** Text tiles shown outside the grid in view mode: `modal: true` (header button + dialog) and `footer: true`. */
const offGrid = (t) => t.kind === "text" && (t.modal || t.footer);
const slug = (s) => String(s).trim().toLowerCase().replace(/[^\p{L}\p{N}]+/gu, "-").replace(/^-|-$/g, "").slice(0, 48) || "dashboard";
const sigOf = (res, extra = "") => {
  const s = JSON.stringify([res.option, res.kpi, res.table, res.markdown, res.error, res.meta?.fields, res.highlight, res.rank, res.gallery, res.format]) + extra;
  let x = 5381;
  for (let i = 0; i < s.length; i++) x = ((x << 5) + x + s.charCodeAt(i)) | 0;
  return `${s.length}:${x}`;
};

function dialog(title, build, { okLabel = "Save", wide = false } = {}) {
  return new Promise((resolve) => {
    const dlg = h("dialog", { class: `modal-dialog dash-dialog${wide ? " wide" : ""}`, "aria-label": title });
    const body = h("form", { class: "modal-body dash-form", method: "dialog" });
    const getter = build(body);
    const ok = h("button", { type: "submit", class: "btn btn-primary", text: okLabel });
    const cancel = h("button", { type: "button", class: "btn btn-secondary", text: "Cancel", onclick: () => dlg.close() });
    let result = null;
    body.addEventListener("submit", (ev) => {
      ev.preventDefault();
      const v = getter();
      if (v === false) return;
      result = v;
      dlg.close();
    });
    body.append(h("div", { class: "modal-footer" }, cancel, ok));
    dlg.append(h("div", { class: "modal-header" }, h("h2", { text: title })), body);
    dlg.addEventListener("close", () => (dlg.remove(), resolve(result)));
    document.body.append(dlg);
    dlg.showModal();
    body.querySelector("input, textarea, select")?.focus();
  });
}

const field = (label, control, hint) => h("label", { class: "dash-field" }, h("span", { class: "dash-field-label", text: label }), control, hint ? h("span", { class: "dash-field-hint", text: hint }) : null);

export function promptName({ title, label, value = "", okLabel = "Save" }) {
  return dialog(
    title,
    (form) => {
      const input = h("input", { type: "text", class: "input", value, required: true, maxlength: 80 });
      form.append(field(label, input));
      return () => input.value.trim() || false;
    },
    { okLabel }
  );
}

export class DashApp {
  constructor({ root, listEl, newBtn, hooks }) {
    this.root = root;
    this.listEl = listEl;
    this.hooks = hooks;
    this.name = null;
    this.dash = null;
    this.pageId = null;
    this.filters = {};
    this.cross = [];
    this.edit = false;
    this.ix = false; // "Edit interactions" mode (inside edit mode)
    this.ixSource = null;
    this.ixUndo = [];
    this.dirty = false;
    this.tiles = new Map();
    this.info = new Map();
    this.token = 0;
    this.ctrl = null;
    this.list = [];
    this.charts = [];
    this.paramDefs = [];
    this.paramRaw = [];
    this.params = {};
    this.stack = [];
    this.present = false;
    this.player = ui.createPlayer(() => this._paintHeading());
    ensureStyles();
    this.scheduleRender = debounce(() => this.renderNow(), 120);
    newBtn.addEventListener("click", () => this.createNew());
    this._build();
    window.addEventListener("hashchange", () => this._fromHash(true));
    window.matchMedia?.("(prefers-color-scheme: dark)").addEventListener?.("change", () => this.rerenderTheme());
    window.addEventListener("beforeunload", (e) => {
      if (this.dirty) {
        e.preventDefault();
        e.returnValue = "";
      }
    });
    // Capture phase: runs before an open popover closes itself, so Esc that closes a popover/menu
    // never also clears the selection.
    document.addEventListener("keydown", (e) => this._onKey(e), true);
  }

  // ------------------------------------------------------------ shell

  _build() {
    this.titleEl = h("h1", { class: "panel-title dash2-title" });
    this.titleInput = h("input", { class: "input dash2-title-input", "aria-label": "Dashboard title", hidden: true });
    this.titleInput.addEventListener("input", () => {
      this.dash.title = this.titleInput.value;
      this._dirty();
    });
    this.statusEl = h("span", { class: "dash2-status muted", id: "dash2-status", role: "status", "aria-live": "polite" });
    this.btnEdit = h("button", { type: "button", class: "btn btn-secondary", id: "dash2-edit", text: "Edit", onclick: () => this.setEdit(true) });
    this.btnAdd = h("button", { type: "button", class: "btn btn-secondary", id: "dash2-add", text: "+ Add tile", "aria-haspopup": "menu", onclick: (e) => this._addMenu(e.currentTarget) });
    this.btnFilters = h("button", { type: "button", class: "btn btn-secondary", id: "dash2-filters-btn", text: "Filters…", onclick: () => this.editFilters() });
    this.btnParams = h("button", { type: "button", class: "btn btn-secondary", id: "dash2-params-btn", text: "Parameters…", title: "Selectors such as indicator, year or countries that tiles reference as {{id}}", onclick: () => this.editParams() });
    this.btnInteract = h("button", { type: "button", class: "btn btn-secondary dash2-ix-btn", id: "dash2-interact", "aria-pressed": "false", title: "Choose how a click on one tile affects the others", onclick: () => this.setInteract(!this.ix) }, h("span", { class: "dash2-ix-dot", "aria-hidden": "true" }), "Interactions");
    this.btnSave = h("button", { type: "button", class: "btn btn-primary", id: "dash2-save", text: "Save", onclick: () => this.save() });
    this.btnDiscard = h("button", { type: "button", class: "btn btn-ghost", id: "dash2-discard", text: "Discard", onclick: () => this.discard() });
    this.btnRefresh = h("button", { type: "button", class: "btn btn-ghost", text: "Refresh", onclick: () => this.renderNow() });
    this.btnBack = h("button", { type: "button", class: "btn btn-ghost", text: "← Project dashboard", onclick: () => this.showLegacy() });
    this.btnSearch = h("button", { type: "button", class: "dash2-search", id: "dash2-search", title: "Search pages, tiles, values and charts (/)", "aria-label": "Search this dashboard (press /)", onclick: () => this.openSearch() }, ui.icon("search", 15), h("span", { text: "Search" }), h("kbd", { text: "/" }));
    this.aboutEl = h("span", { class: "dash2-about" });
    this.btnDark = h("button", { type: "button", class: "kq-icon-btn dash2-icon", id: "dash2-dark", "aria-label": "Toggle dark mode", title: "Dark mode", onclick: () => document.getElementById("theme-toggle")?.click() });
    this.btnPresent = h("button", { type: "button", class: "kq-icon-btn dash2-icon", id: "dash2-present", "aria-pressed": "false", onclick: () => this.setPresent(!this.present) });
    this.navEl = h("nav", { class: "dash2-tabs", role: "tablist", "aria-label": "Dashboard pages" });
    this.tabsEl = this.navEl;
    this.toolbar = h(
      "div",
      { class: "panel-toolbar dash2-toolbar" },
      h("div", { class: "toolbar-left" }, this.titleEl, this.titleInput, this.statusEl),
      h("div", { class: "toolbar-right" }, this.btnSearch, this.aboutEl, this.btnDark, this.btnPresent, this.btnBack, this.btnRefresh, this.btnParams, this.btnFilters, this.btnAdd, this.btnInteract, this.btnDiscard, this.btnSave, this.btnEdit)
    );
    this.headEl = h("div", { class: "dash2-head", id: "dash2-head" });
    this.barEl = h("div", { class: "dash2-filterbar", "aria-label": "Filters" });
    this.chipsEl = h("div", { class: "dash2-chips", "aria-live": "polite" });
    this.ixBar = h("div", { class: "dash2-ixbar", id: "dash2-ixbar", role: "status", "aria-live": "polite", hidden: true });
    this.gridEl = h("div", { class: "dgrid", id: "dash2-grid" });
    this.footEl = h("footer", { class: "dash2-foot", id: "dash2-foot" });
    this.inner = h("div", { class: "dash2-inner" }, this.headEl, this.barEl, this.chipsEl, this.gridEl, this.footEl);
    this.scroll = h("div", { class: "dash2-scroll" }, this.inner);
    this.root.append(this.toolbar, this.navEl, this.ixBar, this.scroll);
    this.canvas = new GridCanvas(this.gridEl, {
      cols: () => this.page()?.columns || 12,
      getTiles: () => this._layoutTiles(),
      isEditing: () => this.edit && !this.ix,
      elFor: (id) => this.tiles.get(id)?.el,
      onCommit: (tiles) => this._commitLayout(tiles),
    });
    new ResizeObserver(() => this.canvas.apply()).observe(this.gridEl);
    this.gridEl.addEventListener("click", (ev) => this._ixClick(ev));
    this.gridEl.addEventListener("keydown", (ev) => {
      if (this.ix && (ev.key === "Enter" || ev.key === " ") && ev.target.classList?.contains("dtile")) {
        ev.preventDefault();
        this._ixClick(ev);
      }
    });
    this.host = {
      editing: () => this.edit,
      filterDef: (id) => this.dash?.filters?.find((f) => f.id === id),
      filterState: (id) => this.filters[id],
      filterInfo: (id) => this.info.get(id)?.data,
      ensureInfo: (id) => this.ensureInfo(id),
      setFilter: (id, v) => this.setFilter(id, v, "slicer"),
      chartClick: (tileId, sel, additive, res) => this.chartClick(tileId, sel, additive, res),
      clearCross: (tileId) => this.clearCross(tileId),
      actions: this.actions,
      sub: (text) => core.substitute(text, this.params, this.paramDefs),
      params: () => this.params,
      paramDefs: () => this.paramDefs,
      tileClick: (tile, datum) => this.tileClick(tile, datum),
      multiLabels: () => this._multiLabels(),
      kpiIndex: (id) => (this.page()?.tiles || []).filter((t) => t.kind === "kpi").findIndex((t) => t.id === id),
      galleryStore: () => this._galleryStore(),
      openChart: (name, list) => this.openChart(name, list),
    };
    this._paintIcons();
  }

  /** Tiles the grid lays out. In view mode off-grid text and the hero heading are lifted out and rows close up. */
  _layoutTiles() {
    const page = this.page();
    const tiles = page?.tiles || [];
    if (this.edit) return tiles;
    const hero = core.heroTile(page);
    const shift = hero ? hero.h || 1 : 0;
    return tiles.filter((t) => !offGrid(t) && t !== hero).map((t) => (shift ? { ...t, y: Math.max(0, t.y - shift) } : t));
  }

  get actions() {
    return {
      download: () => apiDownload(`/api/dashboards/${encodeURIComponent(this.name)}/export`, {}, `${this.name}.html`).catch((e) => toast(e.message, "error")),
      refresh: () => this.renderNow(),
      settings: (id) => this.editTile(id),
      duplicate: (id) => this.duplicateTile(id),
      remove: (id) => this.removeTile(id),
      editChart: (tile) => this.hooks.editChart(tile.chart),
      focus: (id) => this.focus(id),
    };
  }

  page() {
    return this.dash?.pages.find((p) => p.id === this.pageId) || this.dash?.pages[0];
  }

  get active() {
    return !this.root.hidden && !!this.dash;
  }

  /** Dashboard open AND its Studio tab on screen. */
  get onScreen() {
    return this.active && !this.root.closest(".tab-panel")?.hidden;
  }

  // ------------------------------------------------------------ list (sidebar)

  async refreshList() {
    try {
      this.list = await apiFetch("/api/dashboards");
    } catch (err) {
      this.list = [];
      toast(err.message, "error");
    }
    this.listEl.textContent = "";
    for (const d of this.list) {
      const open = h("button", { type: "button", class: `nav-item${d.name === this.name ? " active" : ""}`, "data-dash": d.name, onclick: () => this.hooks.show(() => this.open(d.name)) }, h("span", { class: "nav-icon", "aria-hidden": "true", text: "▦" }), h("span", { class: "nav-name", text: d.title || d.name }));
      const ren = h("button", { type: "button", class: "btn btn-ghost btn-sm", "aria-label": `Rename ${d.title || d.name}`, title: "Rename", text: "✎", onclick: () => this.rename(d) });
      const del = h("button", { type: "button", class: "btn btn-ghost btn-sm", "aria-label": `Delete ${d.title || d.name}`, title: "Delete", text: "✕", onclick: () => this.remove(d) });
      this.listEl.append(h("li", { class: "dash-list-item" }, open, h("span", { class: "dash-list-actions" }, ren, del)));
    }
  }

  async createNew() {
    const title = await promptName({ title: "New dashboard", label: "Name", okLabel: "Create" });
    if (!title) return;
    let name = slug(title);
    const taken = new Set(this.list.map((d) => d.name));
    for (let i = 2; taken.has(name); i++) name = `${slug(title)}-${i}`;
    const dash = { name, title, version: 2, theme: "auto", filters: [], cross_filter: true, pages: [{ id: "page1", title: "Overview", columns: 12, tiles: [] }] };
    try {
      await apiFetch(`/api/dashboards/${encodeURIComponent(name)}`, { method: "PUT", body: JSON.stringify({ dashboard: dash }) });
      await this.refreshList();
      this.hooks.show(() => this.open(name, { edit: true }));
    } catch (err) {
      toast(err.message, "error");
    }
  }

  async rename(d) {
    const title = await promptName({ title: "Rename dashboard", label: "Name", value: d.title || d.name });
    if (!title) return;
    try {
      const cur = await apiFetch(`/api/dashboards/${encodeURIComponent(d.name)}`);
      cur.dashboard.title = title;
      await apiFetch(`/api/dashboards/${encodeURIComponent(d.name)}`, { method: "PUT", body: JSON.stringify({ dashboard: cur.dashboard }) });
      if (this.name === d.name && this.dash) {
        this.dash.title = title;
        this._paintToolbar();
      }
      await this.refreshList();
    } catch (err) {
      toast(err.message, "error");
    }
  }

  async remove(d) {
    const ok = await confirmDialog({ title: `Delete dashboard "${d.title || d.name}"?`, message: "Its layout and filters are removed. Your charts and data are untouched. You can undo right after.", confirmLabel: "Delete dashboard" });
    if (!ok) return;
    try {
      const res = await apiFetch(`/api/dashboards/${encodeURIComponent(d.name)}`, { method: "DELETE" });
      lsSet(`kalq-dash:${d.name}`, null);
      if (this.name === d.name) this.showLegacy();
      await this.refreshList();
      undoToast(`Deleted dashboard "${d.title || d.name}"`, async () => {
        await apiFetch(`/api/dashboards/${encodeURIComponent(d.name)}`, { method: "PUT", body: JSON.stringify({ yaml: res.yaml }) });
        await this.refreshList();
      });
    } catch (err) {
      toast(err.message, "error");
    }
  }

  async convertLegacy() {
    try {
      const charts = await apiFetch("/api/charts");
      if (!charts.length) return toast("Save a chart first", "error");
      let name = "project";
      const taken = new Set(this.list.map((d) => d.name));
      for (let i = 2; taken.has(name); i++) name = `project-${i}`;
      const tiles = charts.map((c, i) => ({
        id: `t${i + 1}`,
        kind: "chart",
        chart: c.name,
        ...(c.title ? { title: c.title } : {}),
        x: (i % 2) * 6,
        y: Math.floor(i / 2) * 4,
        w: 6,
        h: 4,
      }));
      const dash = { name, title: "Project dashboard", version: 2, filters: [], cross_filter: true, pages: [{ id: "page1", title: "Overview", columns: 12, tiles }] };
      await apiFetch(`/api/dashboards/${name}`, { method: "PUT", body: JSON.stringify({ dashboard: dash }) });
      await this.refreshList();
      await this.open(name, { edit: true });
    } catch (err) {
      toast(err.message, "error");
    }
  }

  // ------------------------------------------------------------ open / close

  showLegacy() {
    this.player.stop();
    this.setPresent(false);
    this.ctrl?.abort();
    this.name = null;
    this.dash = null;
    this.root.hidden = true;
    lsSet(LS_LAST, null);
    this._disposeTiles();
    try {
      history.replaceState(null, "", location.pathname + location.search);
    } catch (_) {}
    this.hooks.legacy(true);
    this.listEl.querySelectorAll(".nav-item").forEach((b) => b.classList.remove("active"));
  }

  /** Called when the Dashboard tab becomes visible. Returns true when a v2 dashboard handled it. */
  async activate() {
    await this.refreshList();
    const p = new URLSearchParams(location.hash.slice(1));
    const want = p.get("dash") || lsGet(LS_LAST);
    if (this.dash && this.name) {
      this.renderNow();
      return true;
    }
    if (want && this.list.some((d) => d.name === want)) {
      await this.open(want);
      return true;
    }
    this.hooks.legacy(true);
    return false;
  }

  async open(name, { edit = false } = {}) {
    try {
      const res = await apiFetch(`/api/dashboards/${encodeURIComponent(name)}`);
      this._disposeTiles();
      this.name = name;
      this.dash = res.dashboard;
      this.info.clear();
      this.cross = [];
      this.filters = {};
      this.stack = [];
      this.player.stop();
      this.dirty = false;
      this.edit = false;
      await this._loadParams();
      const saved = (() => {
        try {
          return JSON.parse(lsGet(`kalq-dash:${name}`) || "null");
        } catch (_) {
          return null;
        }
      })();
      this.pageId = saved?.page && this.dash.pages.some((p) => p.id === saved.page) ? saved.page : this.dash.pages[0]?.id;
      for (const f of this.dash.filters || []) if (Array.isArray(f.default) ? f.default.length : f.default != null) this.filters[f.id] = f.default;
      if (saved?.filters) this.filters = saved.filters;
      this.params = core.paramState(this.paramDefs, saved?.params || null);
      this._fromHash(false);
      lsSet(LS_LAST, name);
      this.hooks.legacy(false);
      this.root.hidden = false;
      this.listEl.querySelectorAll(".nav-item").forEach((b) => b.classList.toggle("active", b.dataset.dash === name));
      this._paintAll();
      if (edit) this.setEdit(true);
      this.renderNow();
    } catch (err) {
      toast(err.message, "error");
      this.showLegacy();
    }
  }

  _disposeTiles() {
    for (const t of this.tiles.values()) t.dispose();
    this.tiles.clear();
    this.gridEl.textContent = "";
  }

  // ------------------------------------------------------------ hash + persistence

  _fromHash(rerender) {
    const p = new URLSearchParams(location.hash.slice(1));
    if (p.get("dash") !== this.name || !this.dash) return;
    try {
      if (p.has("f")) this.filters = JSON.parse(p.get("f")) || {};
      if (p.has("x")) this.cross = JSON.parse(p.get("x")) || [];
    } catch (_) {}
    if (p.has("p")) this.params = core.decodeParams(p.get("p"), this.paramDefs);
    const pg = p.get("page");
    if (pg && this.dash.pages.some((x) => x.id === pg)) this.pageId = pg;
    this.stack = (p.get("back") || "").split(",").filter((id) => id && this.dash.pages.some((x) => x.id === id));
    if (p.get("present") === "1") this.setPresent(true, false);
    if (rerender) {
      this._paintAll();
      this.scheduleRender();
    }
  }

  _persist() {
    const p = new URLSearchParams();
    p.set("dash", this.name);
    p.set("page", this.pageId);
    if (Object.keys(this.filters).length) p.set("f", JSON.stringify(this.filters));
    if (this.cross.length) p.set("x", JSON.stringify(this.cross));
    const enc = core.encodeParams(this.params, this.paramDefs);
    if (enc) p.set("p", enc);
    if (this.stack.length) p.set("back", this.stack.join(","));
    if (this.present) p.set("present", "1");
    try {
      history.replaceState(null, "", `${location.pathname}${location.search}#${p}`);
    } catch (_) {}
    lsSet(`kalq-dash:${this.name}`, JSON.stringify({ filters: this.filters, page: this.pageId, params: this.params }));
  }

  // ------------------------------------------------------------ painting

  _paintToolbar() {
    this.titleEl.textContent = this.dash.title || this.name;
    this.titleEl.hidden = this.edit;
    this.titleInput.hidden = !this.edit;
    this.titleInput.value = this.dash.title || "";
    this.root.classList.toggle("editing", this.edit);
    this.btnEdit.hidden = this.edit;
    for (const b of [this.btnAdd, this.btnFilters, this.btnParams, this.btnSave, this.btnDiscard, this.btnInteract]) b.hidden = !this.edit;
    for (const b of [this.btnSearch, this.aboutEl, this.btnDark, this.btnPresent]) b.hidden = this.edit;
    this._paintAbout();
    this.btnInteract.setAttribute("aria-pressed", String(this.ix));
    this.btnInteract.classList.toggle("on", this.ix);
    this.root.classList.toggle("interacting", this.ix);
    this.btnBack.hidden = this.edit || this.present;
    this.btnRefresh.hidden = this.edit || this.present;
    this.btnEdit.hidden = this.edit || this.present;
  }

  _paintTabs() {
    this.tabsEl.textContent = "";
    const cur = this.page();
    // On a hidden (detail) page the tab it was opened from stays highlighted.
    const lit = cur?.hidden ? [...this.stack].reverse().find((id) => !this.dash.pages.find((p) => p.id === id)?.hidden) : cur?.id;
    for (const p of this.dash.pages) {
      if (p.hidden && !this.edit) continue;
      const on = p.id === lit;
      const b = h("button", { type: "button", role: "tab", class: `dash2-tab${on ? " active" : ""}${p.hidden ? " is-hidden" : ""}`, "aria-selected": on ? "true" : "false", "data-page": p.id, title: p.hidden ? "Hidden page: reached by drilling from a tile" : null, onclick: () => this.setPage(p.id) }, core.substitute(p.title || p.id, this.params, this.paramDefs), p.hidden && this.edit ? h("span", { class: "dash2-tab-tag", text: "hidden" }) : null);
      this.tabsEl.append(b);
      if (this.edit && p.id === this.pageId) {
        this.tabsEl.append(
          h("button", { type: "button", class: "btn btn-ghost btn-sm", id: "dash2-page-settings", "aria-label": `Page settings for ${p.title}`, title: "Page settings (name, hidden, back)", text: "✎", onclick: () => this.pageSettings(p) }),
          ...(this.dash.pages.length > 1 ? [h("button", { type: "button", class: "btn btn-ghost btn-sm", "aria-label": `Delete page ${p.title}`, title: "Delete page", text: "✕", onclick: () => this.deletePage(p) })] : [])
        );
      }
    }
    if (this.edit) this.tabsEl.append(h("button", { type: "button", class: "dash2-tab add", id: "dash2-add-page", "aria-label": "Add page", text: "+ Page", onclick: () => this.addPage() }));
    const visible = this.dash.pages.filter((p) => !p.hidden).length;
    this.tabsEl.hidden = visible < 2 && !this.edit;
    // Few pages: the tabs become the top nav inside the header row (Atlas-style); otherwise their own row.
    const inline = !this.edit && visible <= 6;
    if (inline && this.navEl.parentNode !== this.toolbar) this.toolbar.insertBefore(this.navEl, this.toolbar.children[1]);
    else if (!inline && this.navEl.parentNode === this.toolbar) this.toolbar.after(this.navEl);
    this.root.classList.toggle("inline-nav", inline);
  }

  // ------------------------------------------------------------ parameters, heading, about, footer

  async _loadParams() {
    let raw = null;
    try {
      raw = await apiFetch(`/api/dashboards/${encodeURIComponent(this.name)}/params`);
    } catch (_) {
      raw = null;
    }
    if (!Array.isArray(raw)) raw = Array.isArray(this.dash?.parameters) ? this.dash.parameters : [];
    const byId = new Map((this.dash?.parameters || []).map((d) => [d.id, d]));
    // keep YAML-only hints (pages) the endpoint may not echo
    this.paramRaw = raw.map((d) => ({ ...byId.get(d.id), ...d, pages: d.pages ?? byId.get(d.id)?.pages }));
    this.paramDefs = core.normParams(this.paramRaw);
    this.params = core.paramState(this.paramDefs, this.params);
  }

  _pageParams() {
    return core.paramsForPage(this.page(), this.paramDefs);
  }

  _multiLabels() {
    const d = this._pageParams().find((x) => x.kind === "multi");
    return d ? (this.params[d.id] || []).map((v) => core.labelOf(d, v)) : null;
  }

  _paintHeading() {
    const el = this.headEl;
    el.textContent = "";
    if (!this.dash) return;
    const page = this.page();
    const showBack = !!page && (page.back || (page.hidden && this.stack.length)) && !this.edit;
    const defs = this.edit ? [] : this._pageParams();
    const hero = this.edit ? null : core.heroTile(page);
    const many = this.dash.pages.filter((p) => !p.hidden).length > 1 || page?.hidden;
    if (!showBack && !defs.length && !many && !page?.description && !hero) {
      el.hidden = true;
      return;
    }
    el.hidden = false;
    if (showBack) el.append(h("button", { type: "button", class: "kq-link dash2-back", id: "dash2-backbtn", onclick: () => this.back() }, ui.icon("back", 15), "Back"));
    const sub = (t) => core.substitute(t, this.params, this.paramDefs);
    const parts = hero ? core.heroParts(sub(hero.markdown || "")) : null;
    const desc = parts ? h("div", { class: "dash2-page-desc" }) : page?.description ? h("p", { class: "dash2-page-desc", text: sub(page.description) }) : null;
    if (parts && parts.body) desc.innerHTML = renderMarkdown(parts.body);
    const titleText = parts ? parts.title : many || page?.description ? sub(page?.title || page?.id || "") : "";
    const acts = this.edit ? [] : core.pageActions(this.dash, page, this.paramDefs, this.params);
    const actBox = acts.length ? h("div", { class: "kq-actions" }) : null;
    for (const a of acts)
      actBox.append(
        h("button", {
          type: "button",
          class: a.primary ? "kq-btn kq-btn-primary" : "kq-btn",
          "data-action": a.primary ? "view" : "add",
          text: a.label,
          onclick: () => {
            this.setParam(a.set, a.value, { render: false });
            this.goPage(a.page);
          },
        }),
      );
    const text = h("div", { class: "dash2-head-text" }, titleText ? h("h2", { class: "dash2-page-title", text: titleText }) : null, desc, actBox);
    const box = h("div", { class: "kq-params", id: "dash2-params" });
    for (const d of [...defs].sort((a, b) => Number(!!a.play) - Number(!!b.play))) box.append(ui.paramControl(d, this.params[d.id], (v) => this.setParam(d.id, v), { player: this.player, get: (id) => this.params[id] }));
    el.append(h("div", { class: "dash2-head-row" }, text, box));
  }

  setParam(id, value, { render = true } = {}) {
    const def = this.paramDefs.find((d) => d.id === id);
    if (!def) return;
    const v = core.coerceParam(def, value);
    if (core.sameValue(v, this.params[id])) return;
    this.params = { ...this.params, [id]: v };
    this._afterParams(render);
  }

  _afterParams(render = true) {
    this._paintHeading();
    this._paintTabs();
    for (const tv of this.tiles.values()) {
      tv.updateTitle();
      tv.paintSelected?.();
    }
    this._persist();
    if (render) this.scheduleRender();
  }

  /** Execute a tile's on_click (set a parameter and/or drill to a page). Returns true when handled. */
  tileClick(tile, datum) {
    if (this.edit) return false;
    const act = core.resolveClick(tile.on_click, datum, this.paramDefs);
    if (!act) return false;
    if (act.set) this.params = core.applyClick(this.params, act, this.paramDefs);
    if (act.drill && this.dash.pages.some((p) => p.id === act.drill)) this.goPage(act.drill, { drill: true });
    else this._afterParams(true);
    return true;
  }

  /** Navigate; `drill` keeps a back-stack so the detail page shows "Back". */
  goPage(id, { drill = false } = {}) {
    if (!this.dash.pages.some((p) => p.id === id)) return;
    this.player.stop();
    if (drill) {
      if (id !== this.pageId) this.stack.push(this.pageId);
    } else this.stack = [];
    const same = id === this.pageId;
    this.pageId = id;
    this.cross = [];
    this.ixSource = null;
    this._paintTabs();
    this._paintHeading();
    this._paintChips();
    if (!same) this._buildTiles();
    else for (const tv of this.tiles.values()) (tv.updateTitle(), tv.paintSelected?.());
    this._paintFoot();
    this._persist();
    this.scroll.scrollTop = 0;
    this.renderNow();
  }

  back() {
    const prev = this.stack.pop();
    const target = prev && this.dash.pages.some((p) => p.id === prev) ? prev : this.dash.pages.find((p) => !p.hidden)?.id;
    const keep = this.stack.slice();
    this.goPage(target);
    this.stack = keep;
    this._persist();
    this._paintHeading();
  }

  _modalTiles() {
    return (this.dash?.pages || []).flatMap((p) => p.tiles.filter((t) => t.kind === "text" && t.modal));
  }

  _paintAbout() {
    this.aboutEl.textContent = "";
    for (const t of this._modalTiles()) {
      const label = core.substitute(t.title || "About", this.params, this.paramDefs);
      this.aboutEl.append(h("button", { type: "button", class: "kq-icon-btn dash2-icon", "data-about": t.id, "aria-label": label, title: label, onclick: () => this.openAbout(t) }, ui.icon("info", 17)));
    }
  }

  openAbout(t) {
    const md = h("div", { class: "dtile-md dash2-about-md" });
    md.innerHTML = renderMarkdown(core.substitute(t.markdown || "", this.params, this.paramDefs));
    ui.modal(core.substitute(t.title || "About", this.params, this.paramDefs), md, { className: "dash2-modal" });
  }

  _paintFoot() {
    const el = this.footEl;
    el.textContent = "";
    if (!this.dash || this.edit) {
      el.hidden = true;
      return;
    }
    const all = this.dash.pages.flatMap((p) => p.tiles);
    const ft = all.find((t) => t.kind === "text" && t.footer);
    const about = this._modalTiles()[0];
    if (!ft && !about && !this.dash.footer) {
      el.hidden = true;
      return;
    }
    el.hidden = false;
    const left = h("div", { class: "dash2-foot-text" });
    const src = ft ? ft.markdown : this.dash.footer;
    if (src) left.innerHTML = renderMarkdown(core.substitute(src, this.params, this.paramDefs));
    else left.textContent = this.dash.title || this.name;
    el.append(left);
    if (about) el.append(h("button", { type: "button", class: "kq-link", onclick: () => this.openAbout(about) }, ui.icon("info", 15), core.substitute(about.title || "About", this.params, this.paramDefs)));
  }

  _paintIcons() {
    this.btnDark.textContent = "";
    const dark = isDarkTheme();
    this.btnDark.append(ui.icon(dark ? "sun" : "moon", 17));
    this.btnDark.setAttribute("aria-pressed", dark ? "true" : "false");
    this.btnPresent.textContent = "";
    this.btnPresent.append(ui.icon(this.present ? "collapse" : "expand", 17));
    const tip = this.present ? "Exit presentation" : "Present: hide the Studio chrome";
    this.btnPresent.title = tip;
    this.btnPresent.setAttribute("aria-label", tip);
    this.btnPresent.setAttribute("aria-pressed", this.present ? "true" : "false");
  }

  setPresent(on, persist = true) {
    this.present = !!on && !!this.dash;
    document.body.classList.toggle("dash-present", this.present);
    this.root.classList.toggle("present", this.present);
    this._paintIcons();
    if (this.dash) this._paintToolbar();
    if (persist && this.dash) this._persist();
    requestAnimationFrame(() => {
      this.canvas.apply();
      this.resize();
    });
  }

  // ------------------------------------------------------------ search palette + gallery

  async _galleryItems() {
    const out = [];
    for (const tv of this.tiles.values()) for (const g of tv.res?.gallery || []) if (!out.some((x) => x.name === g.name)) out.push(g);
    return out;
  }

  async openSearch() {
    if (!this.dash) return;
    const items = core.searchItems({ dash: this.dash, defs: this.paramDefs, gallery: await this._galleryItems(), state: this.params });
    ui.searchDialog({
      title: "Search",
      placeholder: "Search pages, tiles, values and charts…",
      items,
      filter: (list, q) => core.searchFilter(list, q, 60),
      onPick: (it) => {
        if (it.kind === "page") this.goPage(it.page);
        else if (it.kind === "about") {
          const t = this._modalTiles().find((x) => x.id === it.tile);
          if (t) this.openAbout(t);
        } else if (it.kind === "tile") {
          const target = this.dash.pages.find((p) => p.id === it.page);
          if (it.page !== this.pageId) this.goPage(it.page, { drill: !!target?.hidden });
          requestAnimationFrame(() => {
            const el = this.tiles.get(it.tile)?.el;
            el?.scrollIntoView({ block: "center", behavior: ui.reducedMotion() ? "auto" : "smooth" });
            el?.focus({ preventScroll: true });
          });
        } else if (it.kind === "chart") this.openChart(it.chart);
        else if (it.kind === "param") {
          this.params = core.applyClick(this.params, { set: it.param, value: it.value }, this.paramDefs);
          if (it.drill) this.goPage(it.drill, { drill: true });
          else this._afterParams(true);
        }
      },
    });
  }

  _galleryStore() {
    const key = `kalq-dash-saved:${this.name}`;
    return {
      get: () => {
        try {
          return JSON.parse(lsGet(key) || "[]") || [];
        } catch (_) {
          return [];
        }
      },
      set: (v) => lsSet(key, JSON.stringify(v)),
    };
  }

  async openChart(name, list) {
    const items = list || (await this._galleryItems());
    const item = items.find((x) => x.name === name) || { name, title: name };
    const warned = {};
    ui.chartDetail({
      item,
      list: items.some((x) => x.name === name) ? items : [item],
      load: async (n) => {
        const data = await apiFetch(`/api/charts/${encodeURIComponent(n)}`);
        warned[n] = data?.warnings;
        return data?.option || null;
      },
      warnings: (n) => warned[n],
      prepare: (o) => {
        const tl = o?.baseOption?.timeline;
        const { option } = core.stripTitles(o);
        let out = polishOption(option, { card: false });
        if (core.isMapOption(out.baseOption || out)) out = core.mapPrep(out);
        out = { ...out, backgroundColor: "transparent" };
        if (out.baseOption) out.baseOption = { ...out.baseOption, backgroundColor: "transparent" };
        return tl ? out : hideTimeline(out);
      },
      dark: () => isDarkTheme(),
      store: this._galleryStore(),
      onChange: () => {
        for (const tv of this.tiles.values()) tv.gallery?.refresh?.();
      },
    });
  }

  _paintFilterBar() {
    this.barEl.textContent = "";
    const defs = this.dash.filters || [];
    this.barEl.hidden = !defs.length;
    for (const def of defs) {
      const active = isActive(def, this.filters[def.id]);
      const btn = h(
        "button",
        { type: "button", class: `dfilter${active ? " active" : ""}`, "data-filter": def.id, "aria-haspopup": "dialog", "aria-expanded": "false" },
        h("span", { class: "dfilter-label", text: def.label || def.field }),
        h("span", { class: "dfilter-value", text: summarize(def, this.filters[def.id]) }),
        h("span", { class: "caret", "aria-hidden": "true", text: "▾" })
      );
      btn.addEventListener("click", () => openPopover(btn, (box) => this._filterPopover(box, def), { label: `${def.label || def.field} filter`, className: "kpop-filter" }));
      this.barEl.append(btn);
    }
  }

  async _filterPopover(box, def) {
    box.append(h("div", { class: "dfw-loading muted", text: "Loading values…" }));
    const info = await this.ensureInfo(def.id);
    box.textContent = "";
    const body = h("div", { class: "dfw" });
    const w = buildWidget(body, def, this.filters[def.id], info, (v) => this.setFilter(def.id, v, "bar"));
    box.append(h("div", { class: "dfw-head" }, h("strong", { text: def.label || def.field }), h("button", { type: "button", class: "btn btn-ghost btn-sm", text: "Clear", onclick: () => (this.setFilter(def.id, undefined, "outside"), buildWidget(body, def, undefined, info, (v) => this.setFilter(def.id, v, "bar"))) })), body);
    w?.focus?.();
  }

  ensureInfo(id) {
    let e = this.info.get(id);
    if (!e) {
      e = { data: null };
      e.promise = apiFetch(`/api/dashboards/${encodeURIComponent(this.name)}/filter-values/${encodeURIComponent(id)}`)
        .then((d) => (e.data = d))
        .catch((err) => (e.data = { values: [], error: err.message }));
      this.info.set(id, e);
    }
    return e.promise;
  }

  _paintChips() {
    this.chipsEl.textContent = "";
    const chips = [];
    for (const def of this.dash.filters || []) {
      if (!isActive(def, this.filters[def.id])) continue;
      chips.push(h("span", { class: "dchip", "data-chip": def.id }, h("span", { class: "dchip-k", text: `${def.label || def.field}:` }), h("span", { text: summarize(def, this.filters[def.id]) }), h("button", { type: "button", class: "dchip-x", "aria-label": `Clear ${def.label || def.field} filter`, text: "×", onclick: () => this.setFilter(def.id, undefined, "outside") })));
    }
    this.cross.forEach((c, i) => {
      const src = this.page()?.tiles.find((t) => t.id === c.from);
      const srcName = src ? src.title || this.tiles.get(src.id)?.titleEl.textContent || src.id : null;
      const vals = c.values.length > 2 ? `${c.values.slice(0, 2).join(", ")} +${c.values.length - 2}` : c.values.join(", ");
      chips.push(
        h(
          "span",
          { class: "dchip cross", "data-chip": `x-${c.field}`, title: `Selected${srcName ? ` on ${srcName}` : ""}: ${c.field} = ${c.values.join(", ")}. Shift-click adds values; Esc clears.` },
          h("span", { class: "dchip-dot", "aria-hidden": "true" }),
          h("span", { class: "dchip-k", text: `${c.field}` }),
          h("span", { class: "dchip-v", text: vals }),
          h("button", { type: "button", class: "dchip-x", "aria-label": `Clear selection ${c.field}`, text: "×", onclick: () => this.removeCross(i) })
        )
      );
    });
    this.chipsEl.hidden = !chips.length;
    if (chips.length) this.chipsEl.append(...chips, h("button", { type: "button", class: "btn btn-ghost btn-sm dchip-clear", id: "dash2-clear-all", title: this.cross.length ? "Clear filters and selections (Esc clears selections)" : "Clear all filters", text: "Clear all", onclick: () => this.clearAll() }));
  }

  _paintAll() {
    this._paintToolbar();
    this._paintTabs();
    this._paintHeading();
    this._paintFoot();
    this._paintFilterBar();
    this._paintChips();
    this._buildTiles();
    this._persist();
    for (const def of this.dash.filters || []) if (this.page()?.tiles.some((t) => t.kind === "slicer" && t.filter === def.id)) this.ensureInfo(def.id);
  }

  _buildTiles() {
    this._disposeTiles();
    const page = this.page();
    if (!page) return;
    const cols = page.columns || 12;
    page.columns = cols;
    const hero = this.edit ? null : core.heroTile(page);
    const shown = page.tiles.filter((t) => this.edit || (!offGrid(t) && t !== hero));
    if (!shown.length) {
      this.gridEl.append(h("div", { class: "dgrid-empty empty-state" }, h("h3", { text: "This page is empty" }), h("p", { text: this.edit ? "Use “+ Add tile” to place charts, KPIs, text and slicers." : "Click Edit to add tiles." })));
    }
    for (const t of shown) this._addTileView(t);
    this.canvas.apply();
    this._paintInteract();
  }

  _addTileView(t) {
    const tv = new TileView(t, this.host);
    if (this.edit && offGrid(t)) tv.el.classList.add("offgrid");
    if (this.edit && offGrid(t)) tv.el.dataset.offgrid = t.modal ? "Shown as a dialog from the header" : "Shown as the page footer";
    this.tiles.set(t.id, tv);
    this.gridEl.querySelector(".dgrid-empty")?.remove();
    this.gridEl.append(tv.el);
    return tv;
  }

  // ------------------------------------------------------------ filters + cross filtering

  setFilter(id, value, source = "outside") {
    const def = this.host.filterDef(id);
    if (!def) return;
    if (value === undefined || value === null || (Array.isArray(value) && (def.kind === "list" ? !value.length : !value.some((v) => v !== null && v !== "")))) delete this.filters[id];
    else this.filters[id] = value;
    this._paintFilterBar();
    this._paintChips();
    this._persist();
    if (source !== "slicer") this._refreshSlicers();
    this.scheduleRender();
  }

  _refreshSlicers() {
    for (const tv of this.tiles.values()) if (tv.tile.kind === "slicer" && tv.res) tv._paint();
  }

  clearAll() {
    this.filters = {};
    this.cross = [];
    this._paintFilterBar();
    this._paintChips();
    this._persist();
    this._refreshSlicers();
    this._applyHighlights();
    this.scheduleRender();
  }

  removeCross(i) {
    this.cross.splice(i, 1);
    this._afterCross();
  }

  clearCross(tileId) {
    const before = this.cross.length;
    this.cross = this.cross.filter((c) => c.from !== tileId);
    if (this.cross.length !== before) this._afterCross();
  }

  _afterCross() {
    this._paintChips();
    this._persist();
    this._applyHighlights();
    this.scheduleRender();
  }

  _applyHighlights() {
    for (const tv of this.tiles.values()) tv.setCross(this.cross.filter((c) => c.from === tv.tile.id).flatMap((c) => c.values));
  }

  chartClick(tileId, sel, additive, res) {
    if (this.edit || this.dash.cross_filter === false) return;
    // Drill: a year clicked on a time axis sets the matching global filter instead of a cross-filter.
    const def = (this.dash.filters || []).find((f) => String(f.field).toLowerCase() === sel.field.toLowerCase());
    if (def && (/^\d{4}$/.test(sel.value) || res?.meta?.fields?.time === sel.field)) {
      const y = sel.value;
      const v = def.kind === "range" ? [Number(y), Number(y)] : def.kind === "date_range" ? [`${y}-01-01`, `${y}-12-31`] : [y];
      this.setFilter(def.id, v, "outside");
      toast(`Filtered ${def.label || def.field} to ${y}`, "info");
      return;
    }
    const i = this.cross.findIndex((c) => c.from === tileId && c.field === sel.field);
    if (i < 0) this.cross.push({ field: sel.field, values: [sel.value], from: tileId });
    else {
      const c = this.cross[i];
      if (additive) c.values = c.values.includes(sel.value) ? c.values.filter((v) => v !== sel.value) : [...c.values, sel.value];
      else c.values = c.values.length === 1 && c.values[0] === sel.value ? [] : [sel.value];
      if (!c.values.length) this.cross.splice(i, 1);
    }
    this._afterCross();
  }

  // ------------------------------------------------------------ render pipeline

  async renderNow() {
    if (!this.dash || this.root.hidden) return;
    this.ctrl?.abort();
    const ctrl = (this.ctrl = new AbortController());
    const token = ++this.token;
    const t0 = performance.now();
    for (const tv of this.tiles.values()) tv.setLoading(true);
    const page = this.page();
    if (!page || !page.tiles.length) {
      this.statusEl.textContent = "0 tiles";
      return;
    }
    let data;
    try {
      data = await apiFetch(`/api/dashboards/${encodeURIComponent(this.name)}/render`, {
        method: "POST",
        signal: ctrl.signal,
        body: JSON.stringify({ page: page.id, filters: this.filters, cross: this.cross, params: this.params, theme: isDarkTheme() ? "dark" : "light", ...(this.dirty ? { dashboard: this.dash } : {}) }),
      });
    } catch (err) {
      if (err.name === "AbortError" || token !== this.token) return;
      for (const tv of this.tiles.values()) tv.setError(err.message);
      this.statusEl.textContent = "Render failed";
      return;
    }
    if (token !== this.token) return;
    const byId = new Map(data.tiles.map((t) => [t.id, t]));
    let updated = 0;
    let failed = 0;
    for (const tv of this.tiles.values()) {
      const res = byId.get(tv.tile.id);
      if (!res) {
        tv.setError("The server returned no result for this tile");
        failed++;
        continue;
      }
      if (res.error) failed++;
      const refs = core.refsOf(tv.tile);
      const extra = JSON.stringify([...refs].sort().map((id) => this.params[id])) + (tv.tile.kind === "chart" || tv.tile.kind === "map" ? JSON.stringify(this._multiLabels()) : "");
      if (tv.setResult(res, sigOf(res, extra))) updated++;
    }
    this._applyHighlights();
    const ms = Math.round(performance.now() - t0);
    const n = this.tiles.size;
    this.statusEl.textContent = `${n} tile${n === 1 ? "" : "s"} · ${ms} ms${failed ? ` · ${failed} failed` : ""}${updated < n ? ` · ${updated} updated` : ""}`;
    this.statusEl.dataset.ms = String(ms);
  }

  rerenderTheme() {
    this._paintIcons();
    if (!this.active) return;
    for (const tv of this.tiles.values()) tv.retheme();
    this.renderNow();
  }

  resize() {
    for (const tv of this.tiles.values()) tv.resize();
  }

  setPage(id) {
    if (id === this.pageId) return;
    this.goPage(id);
  }

  focus(id) {
    const cur = this.root.querySelector(".dtile.focus");
    document.querySelector(".dfocus-backdrop")?.remove();
    if (cur) {
      cur.classList.remove("focus");
      this.canvas.apply();
    }
    if (!id || cur?.dataset.id === id) return;
    const tv = this.tiles.get(id);
    if (!tv) return;
    tv.el.classList.add("focus");
    const bd = h("div", { class: "dfocus-backdrop", onclick: () => this.focus(null) });
    document.body.append(bd);
    requestAnimationFrame(() => tv.resize());
    tv.el.querySelector(".dtile-menu-btn")?.focus();
  }

  // ------------------------------------------------------------ editing

  _dirty() {
    this.dirty = true;
  }

  setEdit(on) {
    this.edit = on;
    if (!on) {
      this.ix = false;
      this.ixSource = null;
      this.ixUndo = [];
    }
    if (on) this.backup = JSON.stringify(this.dash);
    this.cross = [];
    this.player.stop();
    if (on && this.present) this.setPresent(false);
    this._paintToolbar();
    this._paintTabs();
    this._paintHeading();
    this._paintFoot();
    this._paintChips();
    this._buildTiles();
    this._persist();
    this.renderNow();
  }

  async save() {
    try {
      const res = await apiFetch(`/api/dashboards/${encodeURIComponent(this.name)}`, { method: "PUT", body: JSON.stringify({ dashboard: this.dash }) });
      this.dash = res.dashboard;
      this.dirty = false;
      this.backup = null;
      await this._loadParams();
      toast("Dashboard saved", "success");
      await this.refreshList();
      this.setEdit(false);
    } catch (err) {
      toast(err.message, "error");
    }
  }

  async discard() {
    if (this.dirty && !(await confirmDialog({ title: "Discard changes?", message: "Your edits to this dashboard will be lost.", confirmLabel: "Discard", danger: true }))) return;
    if (this.backup) this.dash = JSON.parse(this.backup);
    this.dirty = false;
    if (!this.dash.pages.some((p) => p.id === this.pageId)) this.pageId = this.dash.pages[0].id;
    this.setEdit(false);
  }

  _commitLayout(sim) {
    const page = this.page();
    for (const s of sim) {
      const t = page.tiles.find((x) => x.id === s.id);
      if (t) Object.assign(t, { x: s.x, y: s.y, w: s.w, h: s.h });
    }
    this._dirty();
    this.canvas.apply();
    this.resize();
  }

  _newId(kind) {
    const used = new Set(this.dash.pages.flatMap((p) => p.tiles.map((t) => t.id)));
    for (let i = 1; ; i++) if (!used.has(`${kind}${i}`)) return `${kind}${i}`;
  }

  async _loadCharts() {
    try {
      this.charts = (await apiFetch("/api/charts")).map((c) => c.name);
    } catch (_) {
      this.charts = [];
    }
  }

  _addMenu(anchor) {
    openPopover(
      anchor,
      (box, close) => {
        const items = [
          ["chart", "Saved chart", "Pick one of your saved charts"],
          ["new", "New chart…", "Build in the chart builder, then place it here"],
          ["kpi", "KPI card", "Big number, change and sparkline from SQL"],
          ["map", "Map", "Choropleth from a saved map chart"],
          ["table", "Table", "Sortable, searchable table from SQL or a table"],
          ["rank", "Ranking", "Top-N list with bars from SQL (label, value)"],
          ["gallery", "Chart gallery", "Browse saved charts by topic, with bookmarks"],
          ["text", "Text / Markdown", "Titles, notes, sources, About dialog or footer"],
          ["slicer", "Slicer", "Put a filter right on the page"],
        ];
        box.append(...items.map(([k, label, hint]) => h("button", { type: "button", class: "dpick", "data-add": k, onclick: () => (close(), this.addTile(k)) }, h("strong", { text: label }), h("span", { class: "muted", text: hint }))));
      },
      { label: "Add tile", className: "kpop-add" }
    );
  }

  async addTile(kind) {
    if (kind === "new") return this.hooks.newChart();
    const tile = await this.tileDialog({ id: this._newId(kind), kind }, true);
    if (tile) this.placeTile(tile);
  }

  placeTile(tile) {
    const page = this.page();
    const [w, hgt] = SIZES[tile.kind] || [4, 3];
    Object.assign(tile, { w: tile.w || w, h: tile.h || hgt });
    Object.assign(tile, nextFreeSpot(page.tiles, tile.w, tile.h, page.columns || 12));
    page.tiles.push(tile);
    this._addTileView(tile);
    this.canvas.apply();
    this._dirty();
    this.renderNow();
    this.tiles.get(tile.id)?.el.scrollIntoView({ block: "nearest" });
  }

  /** Called by app.js after the chart builder saved a chart opened from this dashboard. */
  afterBuilder(name, isNew) {
    if (!this.dash) return;
    if (isNew && this.edit) this.placeTile({ id: this._newId("chart"), kind: "chart", chart: name });
    else this.renderNow();
  }

  duplicateTile(id) {
    const page = this.page();
    const src = page.tiles.find((t) => t.id === id);
    if (!src) return;
    const copy = { ...JSON.parse(JSON.stringify(src)), id: this._newId(src.kind) };
    if (copy.title) copy.title = `${copy.title} (copy)`;
    copy.y = src.y + src.h;
    page.tiles.push(copy);
    compact(page.tiles, copy.id);
    this._addTileView(copy);
    this.canvas.apply();
    this._dirty();
    this.renderNow();
  }

  removeTile(id) {
    const page = this.page();
    const i = page.tiles.findIndex((t) => t.id === id);
    if (i < 0) return;
    const [gone] = page.tiles.splice(i, 1);
    this.tiles.get(id)?.dispose();
    this.tiles.get(id)?.el.remove();
    this.tiles.delete(id);
    compact(page.tiles, null);
    this.canvas.apply();
    this._dirty();
    if (!page.tiles.length) this._buildTiles();
    undoToast(`Removed ${tileLabel(gone.kind)} tile`, () => {
      page.tiles.push(gone);
      this._buildTiles();
      this.renderNow();
    });
  }

  async editTile(id) {
    const page = this.page();
    const t = page.tiles.find((x) => x.id === id);
    if (!t) return;
    const next = await this.tileDialog(JSON.parse(JSON.stringify(t)), false);
    if (!next) return;
    Object.assign(t, next);
    for (const k of Object.keys(t)) if (next[k] === undefined && !["id", "kind", "x", "y", "w", "h"].includes(k)) delete t[k];
    const tv = this.tiles.get(id);
    tv.tile = t;
    tv.updateTitle();
    tv.sig = null;
    this._dirty();
    this.renderNow();
  }

  async tileDialog(tile, isNew) {
    await this._loadCharts();
    const kind = tile.kind;
    return dialog(`${isNew ? "Add" : "Edit"} ${tileLabel(kind).toLowerCase()} tile`, (form) => {
      const title = h("input", { type: "text", class: "input", value: tile.title || "", "data-f": "title" });
      form.append(field("Title", title));
      const get = { title: () => title.value.trim() || undefined };
      if (kind === "chart" || kind === "map") {
        const sel = h("select", { class: "input", "data-f": "chart", required: true }, h("option", { value: "", text: this.charts.length ? "Choose a saved chart…" : "No saved charts yet" }), this.charts.map((c) => h("option", { value: c, text: c, selected: c === tile.chart })));
        form.append(field("Saved chart", sel));
        get.chart = () => sel.value || undefined;
      }
      if (kind === "kpi" || kind === "table" || kind === "rank") {
        const ph = { kpi: "SELECT year, sum(revenue) AS v FROM sales GROUP BY 1 ORDER BY 1", table: "SELECT * FROM sales", rank: "SELECT country AS label, gdp AS value FROM economies WHERE year = {{year}} ORDER BY 2 DESC" }[kind];
        const sql = h("textarea", { class: "input mono", rows: 4, "data-f": "sql", placeholder: ph }, tile.sql || "");
        const lbl = { kpi: "SQL (last row = value, previous row = delta, column v)", table: "SQL", rank: "SQL (columns label, value, optional sub; first rows win)" }[kind];
        form.append(field(lbl, sql, this.dash.parameters?.length ? `Use {{id}} or {{id.label}} for parameters: ${this.dash.parameters.map((d) => d.id).join(", ")}` : null));
        get.sql = () => sql.value.trim() || undefined;
        if (kind === "table") {
          const tbl = h("input", { type: "text", class: "input", value: tile.table || "", placeholder: "or a table name", "data-f": "table" });
          const search = h("input", { type: "checkbox", "data-f": "search", checked: !!tile.search });
          form.append(field("Table (when no SQL)", tbl), h("label", { class: "dash-check" }, search, h("span", { text: "Show a search box and CSV download" })));
          get.table = () => tbl.value.trim() || undefined;
          get.search = () => (search.checked ? true : undefined);
        }
        if (kind === "rank") {
          const lim = h("input", { type: "number", class: "input", min: 1, max: 500, value: tile.limit ?? 10, "data-f": "limit" });
          form.append(field("Rows to show", lim));
          get.limit = () => (lim.value ? Math.max(1, Number(lim.value)) : undefined);
        }
      }
      if (kind === "kpi" || kind === "rank") {
        const f = tile.format || {};
        const prefix = h("input", { type: "text", class: "input", value: f.prefix || "", placeholder: "$", "data-f": "prefix" });
        const suffix = h("input", { type: "text", class: "input", value: f.suffix || "", placeholder: " tn", "data-f": "suffix" });
        const dec = h("input", { type: "number", class: "input", min: 0, max: 8, value: f.decimals ?? "", "data-f": "decimals" });
        const good = h("select", { class: "input", "data-f": "delta_good" }, h("option", { value: "up", text: "Up is good (green)", selected: tile.delta_good !== "down" }), h("option", { value: "down", text: "Down is good (green)", selected: tile.delta_good === "down" }));
        form.append(h("div", { class: "dash-row" }, field("Prefix", prefix), field("Suffix", suffix), field("Decimals", dec)), field("Change colouring", good));
        get.format = () => {
          const o = { kind: "number" };
          if (prefix.value) o.prefix = prefix.value;
          if (suffix.value) o.suffix = suffix.value;
          if (dec.value !== "") o.decimals = Number(dec.value);
          return Object.keys(o).length > 1 ? o : undefined;
        };
        get.delta_good = () => (kind === "kpi" && good.value === "down" ? "down" : undefined);
        if (kind === "rank") good.closest(".dash-field").hidden = true;
        if (kind === "kpi") {
          const vs = h("input", { type: "text", class: "input", value: tile.delta_label || "", placeholder: "vs prior year", "data-f": "delta_label" });
          form.append(field("Change caption", vs));
          get.delta_label = () => vs.value.trim() || undefined;
        }
      }
      if (kind === "text") {
        const md = h("textarea", { class: "input", rows: 6, "data-f": "markdown", placeholder: "**Source:** World Bank" }, tile.markdown || "");
        form.append(field("Markdown", md, "Bold, italic, headings, lists, links and code are supported."));
        get.markdown = () => md.value;
        const place = h("select", { class: "input", "data-f": "placement" }, [["grid", "On the page"], ["modal", "As a dialog opened from the header (About)"], ["footer", "As the dashboard footer"]].map(([v, t]) => h("option", { value: v, text: t, selected: v === (tile.modal ? "modal" : tile.footer ? "footer" : "grid") })));
        form.append(field("Show", place));
        get.modal = () => (place.value === "modal" ? true : undefined);
        get.footer = () => (place.value === "footer" ? true : undefined);
      }
      if (kind === "gallery") {
        const list = h("input", { type: "text", class: "input", value: Array.isArray(tile.charts) ? tile.charts.join(", ") : "", placeholder: "All saved charts", list: "dash-chart-names", "data-f": "charts" });
        form.append(field("Charts (comma-separated; empty = every saved chart)", list, "Topics come from each chart's group. Viewers can bookmark charts; bookmarks stay in their browser."), h("datalist", { id: "dash-chart-names" }, this.charts.map((c) => h("option", { value: c }))));
        get.charts = () => {
          const v = list.value.split(",").map((x) => x.trim()).filter(Boolean);
          return v.length ? v : undefined;
        };
        // ordered topics: one "Topic: chart_a, chart_b" per line -> groups: [{Topic: [...]}, ...]
        const groupsIn = Array.isArray(tile.groups) ? tile.groups : tile.groups && typeof tile.groups === "object" ? Object.entries(tile.groups).map(([k, v]) => ({ [k]: v })) : [];
        const lines = groupsIn.flatMap((g) => Object.entries(g || {}).map(([k, v]) => `${k}: ${[].concat(v || []).join(", ")}`));
        const topics = h("textarea", { class: "input mono", rows: 4, "data-f": "groups", placeholder: "GDP & growth: gdp_share, gdp_growth\nPrices: inflation, rates" }, lines.join("\n"));
        form.append(field("Topics (optional, in tab order)", topics, "One topic per line: a name, a colon, then chart names. Charts listed here join the charts above."));
        get.groups = () => {
          const out = [];
          for (const line of topics.value.split(/\r?\n/)) {
            const i = line.indexOf(":");
            if (i <= 0) continue;
            const names = line.slice(i + 1).split(",").map((x) => x.trim()).filter(Boolean);
            if (names.length) out.push({ [line.slice(0, i).trim()]: names });
          }
          return out.length ? out : undefined;
        };
      }
      if (["kpi", "chart", "map", "rank", "table"].includes(kind)) get.on_click = this._onClickPicker(form, tile);
      if (isTarget(tile)) {
        const cur = interactionMode({ interactions: { "*": tile.interactions?.["*"] } }, null);
        const sel = h("select", { class: "input", "data-f": "interaction" }, modesFor(tile).map((m) => h("option", { value: m, text: MODE_INFO[m].tip, selected: m === cur })));
        form.append(field("When another tile is clicked", sel, "Default for every source tile. Use Interactions in the toolbar to set it per source."));
        get.interactions = () => {
          const probe = { interactions: tile.interactions ? { ...tile.interactions } : undefined };
          setInteraction(probe, "*", sel.value);
          return probe.interactions;
        };
      }
      if (kind === "slicer") {
        const defs = this.dash.filters || [];
        const sel = h("select", { class: "input", "data-f": "filter", required: true }, h("option", { value: "", text: defs.length ? "Choose a filter…" : "Add a filter first (Filters…)" }), defs.map((d) => h("option", { value: d.id, text: d.label || d.field, selected: d.id === tile.filter })));
        form.append(field("Filter", sel));
        get.filter = () => sel.value || undefined;
      }
      return () => {
        const out = { ...tile };
        for (const [k, fn] of Object.entries(get)) {
          const v = fn();
          if (v === undefined) delete out[k];
          else out[k] = v;
        }
        if ((kind === "chart" || kind === "map") && !out.chart) return false;
        if (kind === "slicer" && !out.filter) return false;
        if (kind === "kpi" && !out.sql) return false;
        if (kind === "rank" && !out.sql) return false;
        if (kind === "table" && !out.sql && !out.table) return false;
        return out;
      };
    });
  }

  /** "When clicked" controls for a tile dialog; returns the getter for `on_click`. */
  _onClickPicker(form, tile) {
    const oc = tile.on_click || {};
    const defs = this.dash.parameters || [];
    const pages = this.dash.pages;
    const action = h("select", { class: "input", "data-f": "on_click_action" }, [["", "Nothing special (cross-filter)"], ["set", "Set a parameter"], ["drill", "Open a page (drill down)"]].map(([v, t]) => h("option", { value: v, text: t, selected: v === (oc.drill ? "drill" : oc.set ? "set" : "") })));
    const param = h("select", { class: "input", "data-f": "on_click_param" }, h("option", { value: "", text: defs.length ? "No parameter" : "Add a parameter first (Parameters…)" }), defs.map((d) => h("option", { value: d.id, text: d.label || d.id, selected: d.id === oc.set })));
    const howNow = Object.prototype.hasOwnProperty.call(oc, "value") ? "fixed" : oc.from && oc.from !== "name" ? "field" : "clicked";
    const how = h("select", { class: "input", "data-f": "on_click_how" }, [["clicked", "The clicked item"], ["field", "A field of the clicked item"], ["fixed", "A fixed value"]].map(([v, t]) => h("option", { value: v, text: t, selected: v === howNow })));
    const val = h("input", { type: "text", class: "input", "data-f": "on_click_value", value: howNow === "fixed" ? String(oc.value ?? "") : howNow === "field" ? oc.from || "" : "", placeholder: "value or field name" });
    const page = h("select", { class: "input", "data-f": "on_click_page" }, pages.map((p) => h("option", { value: p.id, text: `${p.title || p.id}${p.hidden ? " (hidden)" : ""}`, selected: p.id === oc.drill })));
    const fParam = field("Parameter", param);
    const fHow = field("Value", how);
    const fVal = field("Value / field", val);
    const fPage = field("Page", page, "Mark detail pages as hidden and give them a Back link in Page settings.");
    const sync = () => {
      const a = action.value;
      fParam.hidden = !a;
      fHow.hidden = !a || !param.value;
      fVal.hidden = fHow.hidden || how.value === "clicked";
      fPage.hidden = a !== "drill";
    };
    [action, param, how].forEach((x) => x.addEventListener("change", sync));
    const box = h("fieldset", { class: "dash-fieldset" }, h("legend", { text: "When clicked" }), action, h("div", { class: "dash-row" }, fParam, fHow), fVal, fPage);
    form.append(box);
    sync();
    return () => {
      const a = action.value;
      if (!a) return undefined;
      const out = {};
      if (a === "drill") out.drill = page.value;
      if (param.value) {
        out.set = param.value;
        if (how.value === "fixed") {
          const raw = val.value.trim();
          out.value = /^-?\d+(\.\d+)?$/.test(raw) ? Number(raw) : raw;
        } else out.from = how.value === "field" && val.value.trim() ? val.value.trim() : "name";
      }
      if (!out.set && !out.drill) return undefined;
      return out;
    };
  }

  async editParams() {
    const result = await dialog(
      "Parameters",
      (form) => {
        const defs = JSON.parse(JSON.stringify(this.dash.parameters || []));
        const rows = h("div", { class: "dpe-rows" });
        form.append(h("p", { class: "muted dpe-intro", text: "Parameters are viewer choices (indicator, year, countries…). Reference them in tile SQL, titles and text as {{id}} or {{id.label}}." }), rows);
        const draw = () => {
          rows.textContent = "";
          defs.forEach((d, i) => {
            const sqlOf = (v) => (typeof v === "string" ? v : v && typeof v === "object" && !Array.isArray(v) ? v.sql || "" : null);
            const mode = Array.isArray(d.options) ? "options" : sqlOf(d.values) !== null ? "sql" : "list";
            const id = h("input", { type: "text", class: "input mono", value: d.id || "", placeholder: "id", "aria-label": "Parameter id", "data-p": "id" });
            const label = h("input", { type: "text", class: "input", value: d.label || "", placeholder: "Label", "aria-label": "Parameter label", "data-p": "label" });
            const kind = h("select", { class: "input", "aria-label": "Parameter kind", "data-p": "kind" }, [["select", "Single choice"], ["multi", "Multiple (chips)"]].map(([v, t]) => h("option", { value: v, text: t, selected: v === (d.kind || "select") })));
            const src = h("select", { class: "input", "aria-label": "Values from", "data-p": "source" }, [["list", "Value list"], ["options", "Labelled options"], ["sql", "SQL query"]].map(([v, t]) => h("option", { value: v, text: t, selected: v === mode })));
            const dflt = h("input", { type: "text", class: "input", value: Array.isArray(d.default) ? d.default.join(", ") : d.default ?? "", placeholder: "Default", "aria-label": "Default value", "data-p": "default" });
            const play = h("input", { type: "checkbox", checked: !!d.play, "data-p": "play" });
            const max = h("input", { type: "number", class: "input", min: 1, max: 50, value: d.max ?? "", placeholder: "Max", "aria-label": "Maximum selections", "data-p": "max" });
            const values = h("div", { class: "dpe-values" });
            const paintValues = () => {
              values.textContent = "";
              const m = src.value;
              if (m === "list") {
                const ta = h("textarea", { class: "input", rows: 2, "data-p": "values", placeholder: "2000, 2001, 2002 or one per line" }, Array.isArray(d.values) ? d.values.join(", ") : "");
                ta.addEventListener("input", () => (d.values = ta.value.split(/[,\n]/).map((x) => x.trim()).filter(Boolean).map((x) => (/^-?\d+(\.\d+)?$/.test(x) ? Number(x) : x))));
                values.append(ta);
              } else if (m === "sql") {
                const ta = h("textarea", { class: "input mono", rows: 2, "data-p": "sql", placeholder: "SELECT DISTINCT year FROM economies ORDER BY 1   (first column = values)" }, sqlOf(d.values) || "");
                ta.addEventListener("input", () => (d.values = { sql: ta.value }));
                values.append(ta);
              } else {
                const opts = Array.isArray(d.options) ? d.options : (d.options = []);
                const list = h("div", { class: "dpe-opts" });
                const drawOpts = () => {
                  list.textContent = "";
                  opts.forEach((o, j) => {
                    const ol = h("input", { type: "text", class: "input", value: o.label ?? "", placeholder: "Label", "aria-label": "Option label", "data-p": "opt-label" });
                    const ov = h("input", { type: "text", class: "input mono", value: o.value ?? "", placeholder: "Value", "aria-label": "Option value", "data-p": "opt-value" });
                    const og = h("input", { type: "text", class: "input", value: o.group ?? "", placeholder: "Group", "aria-label": "Option group" });
                    const of = h("input", { type: "text", class: "input", value: o.format ? (o.format.prefix || "") + "|" + (o.format.suffix || "") + (o.format.decimals !== undefined ? "|" + o.format.decimals : "") : "", placeholder: "prefix|suffix|dec", "aria-label": "Option number format (prefix|suffix|decimals)" });
                    ol.addEventListener("input", () => (o.label = ol.value));
                    ov.addEventListener("input", () => (o.value = ov.value));
                    og.addEventListener("input", () => (o.group = og.value || undefined));
                    of.addEventListener("input", () => {
                      const [pre, suf, dec] = of.value.split("|");
                      const f = { kind: "number" };
                      if (pre) f.prefix = pre;
                      if (suf) f.suffix = suf;
                      if (dec !== undefined && dec !== "") f.decimals = Number(dec);
                      o.format = Object.keys(f).length > 1 ? f : undefined;
                    });
                    list.append(h("div", { class: "dpe-opt" }, ol, ov, og, of, h("button", { type: "button", class: "btn btn-ghost btn-sm", "aria-label": "Remove option", text: "✕", onclick: () => (opts.splice(j, 1), drawOpts()) })));
                  });
                  list.append(h("button", { type: "button", class: "btn btn-ghost btn-sm", "data-p": "add-option", text: "+ Option", onclick: () => (opts.push({ label: "", value: "" }), drawOpts()) }));
                };
                drawOpts();
                values.append(list);
              }
            };
            id.addEventListener("input", () => (d.id = id.value.trim()));
            label.addEventListener("input", () => (d.label = label.value));
            kind.addEventListener("change", () => ((d.kind = kind.value), sync()));
            src.addEventListener("change", () => {
              if (src.value === "options") {
                d.options = (Array.isArray(d.values) ? d.values : []).map((v) => ({ label: String(v), value: v }));
                delete d.values;
              } else {
                delete d.options;
                d.values = src.value === "sql" ? { sql: "" } : [];
              }
              paintValues();
            });
            dflt.addEventListener("input", () => (d.default = dflt.value));
            play.addEventListener("change", () => (d.play = play.checked || undefined));
            max.addEventListener("input", () => (d.max = max.value ? Number(max.value) : undefined));
            const playLbl = h("label", { class: "dash-check" }, play, h("span", { text: "Play button" }));
            const sync = () => {
              playLbl.hidden = kind.value === "multi";
              max.hidden = kind.value !== "multi";
            };
            paintValues();
            sync();
            rows.append(h("div", { class: "dpe-row", "data-param-row": i }, h("div", { class: "dpe-line" }, id, label, kind, src, h("button", { type: "button", class: "btn btn-ghost btn-sm", "aria-label": "Remove parameter", text: "✕", onclick: () => (defs.splice(i, 1), draw()) })), values, h("div", { class: "dpe-line dpe-line2" }, dflt, playLbl, max)));
          });
          if (!defs.length) rows.append(h("p", { class: "muted", text: "No parameters yet." }));
        };
        draw();
        form.append(h("button", { type: "button", class: "btn btn-secondary", id: "dpe-add", text: "+ Add parameter", onclick: () => (defs.push({ id: "", label: "", kind: "select", values: [] }), draw()) }));
        return () => {
          const used = new Set();
          for (const d of defs) {
            d.id = (d.id || slug(d.label || "param").replace(/-/g, "_")).toLowerCase().replace(/[^a-z0-9_]/g, "_");
            if (!/^[a-z]/.test(d.id)) d.id = `p_${d.id}`;
            if (used.has(d.id)) return false;
            used.add(d.id);
            d.label = (d.label || d.id).trim();
            if (d.kind !== "multi") delete d.max;
            else delete d.play;
            if (Array.isArray(d.options)) d.options = d.options.filter((o) => String(o.value ?? "") !== "").map((o) => ({ ...o, label: o.label || String(o.value) }));
            if (d.kind === "multi" && typeof d.default === "string") d.default = d.default.split(",").map((x) => x.trim()).filter(Boolean);
            if (d.default === "" || (Array.isArray(d.default) && !d.default.length && d.kind !== "multi")) delete d.default;
            for (const k of Object.keys(d)) if (d[k] === undefined) delete d[k];
          }
          return defs;
        };
      },
      { okLabel: "Apply", wide: true }
    );
    if (!result) return;
    this.dash.parameters = result;
    // SQL-valued parameters only get their values from the server; keep what we already know until saved.
    const known = new Map(this.paramRaw.map((d) => [d.id, d]));
    const isSql = (v) => typeof v === "string" || (v && typeof v === "object" && !Array.isArray(v));
    this.paramRaw = result.map((d) => (isSql(d.values) && known.get(d.id) ? { ...d, values: known.get(d.id).values, options: known.get(d.id).options } : d));
    this.paramDefs = core.normParams(this.paramRaw);
    this.params = core.paramState(this.paramDefs, this.params);
    this._dirty();
    this._afterParams(true);
  }

  async pageSettings(p) {
    const res = await dialog("Page settings", (form) => {
      const title = h("input", { type: "text", class: "input", value: p.title || "", required: true, maxlength: 80, "data-f": "page-title" });
      const desc = h("input", { type: "text", class: "input", value: p.description || "", placeholder: "One line under the page title", "data-f": "page-desc" });
      const hidden = h("input", { type: "checkbox", checked: !!p.hidden, "data-f": "page-hidden" });
      const back = h("input", { type: "checkbox", checked: !!p.back, "data-f": "page-back" });
      form.append(field("Page name", title, "Can use {{id.label}}, e.g. {{country.label}}"), field("Description", desc), h("label", { class: "dash-check" }, hidden, h("span", { text: "Hidden: not a tab, opened by drilling from a tile" })), h("label", { class: "dash-check" }, back, h("span", { text: "Show “← Back” to the previous page" })));
      return () => (title.value.trim() ? { title: title.value.trim(), description: desc.value.trim() || undefined, hidden: hidden.checked || undefined, back: back.checked || undefined } : false);
    });
    if (!res) return;
    if (res.hidden && this.dash.pages.filter((x) => !x.hidden && x !== p).length === 0) return toast("Keep at least one visible page", "error");
    for (const [k, v] of Object.entries(res)) {
      if (v === undefined) delete p[k];
      else p[k] = v;
    }
    this._dirty();
    this._paintTabs();
    this._paintHeading();
  }

  // ------------------------------------------------------------ edit interactions

  setInteract(on) {
    if (!this.edit) return;
    this.ix = on;
    this.ixSource = null;
    this.focus(null);
    this._paintToolbar();
    this.canvas.apply();
    this._paintInteract();
    if (on) (this.gridEl.querySelector(".dtile.ix-pick") || this.ixBar.querySelector("#dash2-ix-done"))?.focus();
    else this.btnInteract.focus();
  }

  setSource(id) {
    this.ixSource = id;
    this._paintInteract();
    if (id) [...this.tiles.values()].find((tv) => tv.tile.id !== id && tv.ixEl?.querySelector(".ix-opt"))?.focusInteract();
  }

  _ixClick(ev) {
    if (!this.ix) return;
    if (ev.target.closest(".ix-seg, .dtile-actions, button, input, select, a")) return;
    const node = ev.target.closest(".dtile");
    if (!node) return;
    const t = this.page()?.tiles.find((x) => x.id === node.dataset.id);
    if (!t || !isSource(t)) return;
    this.setSource(this.ixSource === t.id ? null : t.id);
  }

  _tileName(t) {
    return t.title || this.tiles.get(t.id)?.titleEl.textContent || t.id;
  }

  setTargetMode(target, mode, keepFocus = false) {
    const before = target.interactions ? JSON.parse(JSON.stringify(target.interactions)) : undefined;
    if (!setInteraction(target, this.ixSource, mode)) return;
    this.ixUndo.push({ id: target.id, before });
    this._dirty();
    this._paintInteract();
    if (keepFocus) this.tiles.get(target.id)?.focusInteract();
  }

  undoInteract() {
    const last = this.ixUndo.pop();
    if (!last) return;
    const t = this.dash.pages.flatMap((p) => p.tiles).find((x) => x.id === last.id);
    if (t) {
      if (last.before) t.interactions = last.before;
      else delete t.interactions;
    }
    this._dirty();
    this._paintInteract();
  }

  _paintInteract() {
    const page = this.page();
    const src = this.ix && this.ixSource ? page?.tiles.find((t) => t.id === this.ixSource) : null;
    if (this.ix && this.ixSource && !src) this.ixSource = null;
    for (const tv of this.tiles.values()) {
      const t = tv.tile;
      if (!this.ix) tv.setInteract(null);
      else if (!src) tv.setInteract(isSource(t) ? { role: "pick" } : { role: "inert" });
      else if (t.id === src.id) tv.setInteract({ role: "source" });
      else if (!isTarget(t)) tv.setInteract({ role: "inert" });
      else tv.setInteract({ role: "target", mode: interactionMode(t, src.id), modes: modesFor(t), sourceName: this._tileName(src), onPick: (m, keep) => this.setTargetMode(t, m, keep) });
    }
    this.ixBar.hidden = !this.ix;
    if (!this.ix) return;
    this.ixBar.textContent = "";
    const msg = h("span", { class: "dash2-ixbar-msg" });
    if (!page?.tiles.some(isSource)) msg.append("Add a chart or map first: clicks on those tiles filter or highlight the rest of the page.");
    else if (!src) msg.append(h("strong", { text: "Select a chart" }), " to choose how clicking it affects the other tiles.");
    else msg.append("Clicks on ", h("strong", { text: this._tileName(src) }), " affect the tiles below. Pick ", h("em", { text: "Filter" }), ", ", h("em", { text: "Highlight" }), " or ", h("em", { text: "None" }), " on each.");
    if (this.dash.cross_filter === false) msg.append(h("span", { class: "dash2-ixbar-warn", text: " Cross-filtering is turned off for this dashboard." }));
    const undo = h("button", { type: "button", class: "btn btn-ghost btn-sm", id: "dash2-ix-undo", text: "Undo", title: "Undo the last interaction change (Ctrl/⌘ Z)", disabled: !this.ixUndo.length, onclick: () => this.undoInteract() });
    const done = h("button", { type: "button", class: "btn btn-secondary btn-sm", id: "dash2-ix-done", text: "Done", onclick: () => this.setInteract(false) });
    this.ixBar.append(h("span", { class: "dash2-ixbar-icon", "aria-hidden": "true" }), msg, h("span", { class: "dash2-ixbar-actions" }, undo, done));
  }

  // ------------------------------------------------------------ keyboard

  _onKey(e) {
    if (!this.active) return;
    const overlay = document.querySelector(".kpop, dialog[open], .dtile-menu");
    if (this.ix && (e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "z" && !overlay && !e.target.closest?.("input, textarea")) {
      e.preventDefault();
      this.undoInteract();
      return;
    }
    const inField = !!e.target.closest?.("input, textarea, select, [contenteditable]");
    if (e.key === "/" && !overlay && !inField && !e.metaKey && !e.ctrlKey && !e.altKey && !this.edit && this.onScreen && !document.querySelector(".kq-pop, .palette[open]")) {
      e.preventDefault();
      this.openSearch();
      return;
    }
    if (e.key !== "Escape" || overlay || document.querySelector(".kq-pop")) return;
    if (this.root.querySelector(".dtile.focus")) return this.actions.focus(null);
    if (this.ix) {
      e.preventDefault();
      if (this.ixSource) this.setSource(null);
      else this.setInteract(false);
      return;
    }
    if (!this.edit && this.cross.length && !inField) {
      e.preventDefault();
      this.cross = [];
      this._afterCross();
      return;
    }
    if (!this.edit && !inField && this.onScreen && this.page()?.back && this.stack.length) {
      e.preventDefault();
      this.back();
      return;
    }
    if (!this.edit && this.present && this.onScreen && !inField) {
      e.preventDefault();
      this.setPresent(false);
    }
  }

  addPage() {
    const n = this.dash.pages.length + 1;
    let id = `page${n}`;
    const used = new Set(this.dash.pages.map((p) => p.id));
    for (let i = n; used.has(id); i++) id = `page${i + 1}`;
    this.dash.pages.push({ id, title: `Page ${n}`, columns: 12, tiles: [] });
    this._dirty();
    this.setPage(id);
  }

  async deletePage(p) {
    if (!(await confirmDialog({ title: `Delete page "${p.title}"?`, message: "Tiles on this page are removed from the dashboard (not your charts).", confirmLabel: "Delete page" }))) return;
    this.dash.pages = this.dash.pages.filter((x) => x !== p);
    this._dirty();
    this.pageId = this.dash.pages[0].id;
    this._paintTabs();
    this._buildTiles();
    this.renderNow();
  }

  async editFilters() {
    let cols = [];
    try {
      const tables = await apiFetch("/api/tables");
      const all = await Promise.all(tables.slice(0, 12).map((t) => apiFetch(`/api/tables/${encodeURIComponent(t.name)}/describe`).catch(() => null)));
      cols = [...new Set(all.flatMap((d) => (d?.columns || []).map((c) => c.name)))];
    } catch (_) {}
    const result = await dialog(
      "Dashboard filters",
      (form) => {
        const defs = JSON.parse(JSON.stringify(this.dash.filters || []));
        const dl = h("datalist", { id: "dash-cols" }, cols.map((c) => h("option", { value: c })));
        const rows = h("div", { class: "dfe-rows" });
        const draw = () => {
          rows.textContent = "";
          defs.forEach((d, i) => {
            const label = h("input", { type: "text", class: "input", value: d.label || "", placeholder: "Label", "aria-label": "Filter label" });
            const fld = h("input", { type: "text", class: "input", list: "dash-cols", value: d.field || "", placeholder: "Column", "aria-label": "Filter column" });
            const kind = h("select", { class: "input", "aria-label": "Filter kind" }, [["list", "Multi-select list"], ["single", "Single select"], ["range", "Numeric range"], ["date_range", "Date range"]].map(([v, t]) => h("option", { value: v, text: t, selected: v === (d.kind || "list") })));
            label.addEventListener("input", () => (d.label = label.value));
            fld.addEventListener("input", () => (d.field = fld.value));
            kind.addEventListener("change", () => (d.kind = kind.value));
            rows.append(h("div", { class: "dfe-row" }, label, fld, kind, h("button", { type: "button", class: "btn btn-ghost btn-sm", "aria-label": "Remove filter", text: "✕", onclick: () => (defs.splice(i, 1), draw()) })));
          });
          if (!defs.length) rows.append(h("p", { class: "muted", text: "No filters yet. Add one to slice every tile that has that column." }));
        };
        draw();
        form.append(rows, dl, h("button", { type: "button", class: "btn btn-secondary", id: "dfe-add", text: "+ Add filter", onclick: () => (defs.push({ id: "", label: "", field: "", kind: "list" }), draw()) }));
        return () => {
          const used = new Set();
          for (const d of defs) {
            if (!d.field?.trim()) return false;
            d.field = d.field.trim();
            d.label = (d.label || d.field).trim();
            let base = d.id || slug(d.label).replace(/-/g, "_");
            let id = base;
            for (let i = 2; used.has(id); i++) id = `${base}_${i}`;
            d.id = id;
            used.add(id);
          }
          return defs;
        };
      },
      { okLabel: "Apply", wide: true }
    );
    if (!result) return;
    this.dash.filters = result;
    for (const id of Object.keys(this.filters)) if (!result.some((d) => d.id === id)) delete this.filters[id];
    this.info.clear();
    this._dirty();
    this._paintFilterBar();
    this._paintChips();
    this._persist();
    this._buildTiles();
    for (const def of result) if (this.page().tiles.some((t) => t.kind === "slicer" && t.filter === def.id)) this.ensureInfo(def.id);
    this.renderNow();
  }
}
