// Kalq Studio "Clean" mode: Power Query-style data cleansing with Applied Steps, column quality
// bars, profiling and suggested fixes. State lives here; the engine runs everything in SQL
// (see /api/clean/* and /api/queries in api_clean.rs).

import { apiFetch, toast } from "./api.js";
import { confirmDialog } from "./ui.js";
import { GROUPS, OPS, icon, openStepForm, renderSteps, stepTitle } from "./clean-steps.js";
import { isSafeSuggestion, kindOf, openMergeDialog, qualityBar, renderProfilePanel, renderSuggestions, typeBadge } from "./clean-profile.js";

const PREVIEW_ROWS = 1000;

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}

const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
const post = (path, body) => apiFetch(path, { method: "POST", body: JSON.stringify(body) });

function fmtCell(v, numeric) {
  if (v == null) return `<span class="cl-null">null</span>`;
  if (typeof v === "number") {
    if (Number.isInteger(v)) return v.toLocaleString("en-US", { useGrouping: false });
    return esc(String(Math.round(v * 1e6) / 1e6));
  }
  if (typeof v === "boolean") return v ? "true" : "false";
  const s = String(v);
  if (s === "") return `<span class="cl-null">(blank)</span>`;
  return esc(s.length > 300 ? `${s.slice(0, 300)}...` : s);
}

export class CleanView {
  /**
   * @param {HTMLElement} root
   * @param {{onSaved:(name:string,res:object)=>void, onClose?:()=>void}} hooks
   */
  constructor(root, hooks = {}) {
    this.root = root;
    this.hooks = hooks;
    this.source = null;
    this.queryName = null;
    this.steps = [];
    this.sel = null; // null = follow the last step
    this.preview = null;
    this.profile = null; // light profile of the shown step
    this.profileKey = "";
    this.detail = new Map();
    this.suggestions = [];
    this.suggLoading = false;
    this.colSel = null;
    this.history = [];
    this.future = [];
    this.dirty = false;
    this.tok = 0;
    this.build();
    document.addEventListener("keydown", (ev) => this.onKey(ev), true);
    document.addEventListener("click", () => this.closeMenus());
    window.addEventListener("blur", () => this.closeMenus());
  }

  get active() {
    return !this.root.hidden && this.root.classList.contains("active");
  }

  get columns() {
    return (this.preview?.columns || []).map((c) => ({ name: c.name, type: c.type }));
  }

  // ------------------------------------------------------------ DOM

  build() {
    const r = this.root;
    r.classList.add("clean");
    r.innerHTML = `
      <div class="cl-progress" id="cl-progress" hidden></div>
      <div class="cl-toolbar" role="toolbar" aria-label="Clean tools">
        <div class="cl-title">
          <span class="cl-title-main" id="cl-title">Clean</span>
          <span class="cl-title-sub muted" id="cl-subtitle"></span>
        </div>
        <div class="cl-ops" id="cl-ops"></div>
        <div class="cl-spacer"></div>
        <button type="button" class="btn btn-ghost btn-sm" id="cl-undo" title="Undo (Ctrl+Z)" aria-label="Undo" disabled>Undo</button>
        <button type="button" class="btn btn-ghost btn-sm" id="cl-redo" title="Redo (Ctrl+Shift+Z)" aria-label="Redo" disabled>Redo</button>
        <button type="button" class="btn btn-primary" id="cl-save">Save as cleaned table</button>
      </div>
      <div class="cl-body">
        <div class="cl-main">
          <div class="cl-banner" id="cl-banner" hidden></div>
          <div class="cl-grid-wrap" id="cl-grid-wrap" tabindex="0" aria-label="Data preview"></div>
          <div class="cl-status" id="cl-status"></div>
          <section class="cl-profile" id="cl-profile" aria-label="Column profile"></section>
        </div>
        <aside class="cl-side" aria-label="Cleaning steps and suggestions">
          <div class="cl-tabs" role="tablist">
            <button type="button" class="cl-tab active" role="tab" data-pane="steps" id="cl-tab-steps" aria-selected="true">Applied steps <span class="cl-tab-n" id="cl-steps-n"></span></button>
            <button type="button" class="cl-tab" role="tab" data-pane="fixes" id="cl-tab-fixes" aria-selected="false">Suggested fixes <span class="cl-tab-n" id="cl-fixes-n"></span></button>
          </div>
          <div class="cl-pane" data-pane="steps" role="tabpanel"><ol class="cl-steps" id="cl-steps"></ol></div>
          <div class="cl-pane" data-pane="fixes" role="tabpanel" hidden><div class="cl-fixes" id="cl-fixes"></div></div>
        </aside>
      </div>
      <div class="cl-menu" id="cl-menu" role="menu" hidden></div>`;
    this.$ = (id) => r.querySelector(`#${id}`);
    this.buildToolbar();
    this.$("cl-undo").addEventListener("click", () => this.undo());
    this.$("cl-redo").addEventListener("click", () => this.redo());
    this.$("cl-save").addEventListener("click", () => this.openSave());
    r.querySelectorAll(".cl-tab").forEach((t) => t.addEventListener("click", () => this.showPane(t.dataset.pane)));
    const wrap = this.$("cl-grid-wrap");
    wrap.addEventListener("click", (ev) => {
      const th = ev.target.closest("th[data-col]");
      if (!th) return;
      if (ev.target.closest("[data-act=col-menu]")) {
        const b = ev.target.closest("[data-act=col-menu]").getBoundingClientRect();
        ev.stopPropagation();
        this.columnMenu(th.dataset.col, b.left, b.bottom + 2);
        return;
      }
      this.selectColumn(th.dataset.col);
    });
    wrap.addEventListener("contextmenu", (ev) => {
      const th = ev.target.closest("th[data-col]");
      if (!th) return;
      ev.preventDefault();
      this.selectColumn(th.dataset.col);
      this.columnMenu(th.dataset.col, ev.clientX, ev.clientY);
    });
  }

  buildToolbar() {
    const host = this.$("cl-ops");
    for (const g of GROUPS) {
      const wrap = el("div", "cl-opgroup");
      const b = el("button", "btn btn-secondary btn-sm cl-opbtn", g);
      b.type = "button";
      b.dataset.group = g;
      b.setAttribute("aria-haspopup", "menu");
      b.append(el("span", "caret", " ▾"));
      b.addEventListener("click", (ev) => {
        ev.stopPropagation();
        const rect = b.getBoundingClientRect();
        const items = Object.entries(OPS).filter(([, d]) => d.group === g);
        this.showMenu(
          rect.left,
          rect.bottom + 4,
          items.map(([op, d]) => ({ op, label: d.label, run: () => this.openForm(op, { defaults: this.colDefaults() }) }))
        );
      });
      wrap.appendChild(b);
      host.appendChild(wrap);
    }
  }

  colDefaults() {
    return this.colSel ? { column: this.colSel } : {};
  }

  showPane(p) {
    this.root.querySelectorAll(".cl-tab").forEach((t) => {
      const on = t.dataset.pane === p;
      t.classList.toggle("active", on);
      t.setAttribute("aria-selected", String(on));
    });
    this.root.querySelectorAll(".cl-pane").forEach((x) => (x.hidden = x.dataset.pane !== p));
  }

  // ------------------------------------------------------------ menus

  closeMenus() {
    const m = this.$("cl-menu");
    if (m) m.hidden = true;
  }

  showMenu(x, y, items, title) {
    const m = this.$("cl-menu");
    m.replaceChildren();
    if (title) m.appendChild(el("div", "cl-menu-title", title));
    for (const it of items) {
      if (it.sep) {
        m.appendChild(el("div", "cl-menu-sep"));
        continue;
      }
      const b = el("button", `cl-menu-item${it.danger ? " danger" : ""}`);
      b.type = "button";
      b.setAttribute("role", "menuitem");
      if (it.op) {
        b.dataset.cleanOp = it.op;
        b.appendChild(icon(it.op));
      } else b.appendChild(el("span", "cl-ic"));
      b.appendChild(document.createTextNode(it.label));
      b.addEventListener("click", (ev) => {
        ev.stopPropagation();
        this.closeMenus();
        it.run();
      });
      m.appendChild(b);
    }
    m.hidden = false;
    const host = this.root.getBoundingClientRect();
    const w = m.offsetWidth;
    const h = m.offsetHeight;
    m.style.left = `${Math.max(4, Math.min(x - host.left, host.width - w - 8))}px`;
    m.style.top = `${Math.max(4, Math.min(y - host.top, host.height - h - 8))}px`;
    m.querySelector(".cl-menu-item")?.focus();
  }

  columnMenu(col, x, y) {
    const c = this.preview?.columns.find((k) => k.name === col);
    if (!c) return;
    const kind = kindOf(c.type);
    const d = { column: col, preselect: true };
    const item = (op, label, extra = {}) => ({ op, label, run: () => this.openForm(op, { defaults: { ...d, ...extra } }) });
    const items = [
      { label: "Show column profile", run: () => this.selectColumn(col) },
      { sep: true },
      item("change_type", "Change type..."),
      kind === "text" && item("trim", "Trim whitespace"),
      kind === "text" && item("case", "Change case..."),
      kind === "text" && item("replace", "Replace values..."),
      kind === "text" && item("split", "Split column..."),
      kind === "text" && { op: "standardize", label: "Merge similar values...", run: () => this.mergeSimilar(col) },
      item("fill", "Fill blanks..."),
      item("drop_nulls", "Remove rows where blank", { columns: [col] }),
      item("dedupe", "Remove duplicates by this column", { columns: [col] }),
      item("filter", "Filter rows..."),
      kind === "number" && item("outliers", "Handle outliers..."),
      kind === "date" && item("extract", "Extract date parts..."),
      { sep: true },
      item("rename", "Rename...", { map: { [col]: col } }),
      item("merge", "Merge with other columns..."),
      item("reorder", "Move to front", { columns: [col] }),
      item("drop_columns", "Remove column", { columns: [col] }),
    ].filter(Boolean);
    this.showMenu(x, y, items, col);
  }

  // ------------------------------------------------------------ open / state

  async openSource(table) {
    if (this.source === table && !this.queryName && this.preview) {
      this.refresh();
      return;
    }
    this.source = table;
    this.queryName = null;
    this.reset([]);
    await this.refresh();
  }

  async openQuery(name) {
    if (this.queryName === name && this.preview && !this.dirty) {
      this.refresh();
      return;
    }
    try {
      const q = await apiFetch(`/api/queries/${encodeURIComponent(name)}`);
      this.source = q.source;
      this.queryName = name;
      this.currentMaterialized = !!q.materialize;
      this.reset(q.steps || []);
      await this.refresh();
    } catch (e) {
      toast(e.message, "error");
    }
  }

  reset(steps) {
    this.steps = steps;
    this.sel = null;
    this.history = [];
    this.future = [];
    this.dirty = false;
    this.preview = null;
    this.profile = null;
    this.colSel = null;
    this.detail.clear();
    this.suggestions = [];
    this.renderAll();
  }

  snapshot() {
    return JSON.stringify(this.steps);
  }

  /** Apply a mutation to the steps list, recording undo history. */
  commit(mutate, { select = null } = {}) {
    this.history.push(this.snapshot());
    if (this.history.length > 100) this.history.shift();
    this.future = [];
    this.steps = mutate(this.steps.map((s) => ({ ...s }))) || this.steps;
    this.sel = select;
    this.dirty = true;
    this.refresh();
  }

  undo() {
    if (!this.history.length) return;
    this.future.push(this.snapshot());
    this.steps = JSON.parse(this.history.pop());
    this.sel = null;
    this.dirty = true;
    this.refresh();
  }

  redo() {
    if (!this.future.length) return;
    this.history.push(this.snapshot());
    this.steps = JSON.parse(this.future.pop());
    this.sel = null;
    this.dirty = true;
    this.refresh();
  }

  addStep(step) {
    this.commit((s) => [...s, step]);
    this.showPane("steps");
  }

  onKey(ev) {
    if (!this.active) return;
    if (document.querySelector("dialog[open]")) return;
    const t = ev.target;
    if (t && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName))) return;
    const mod = ev.ctrlKey || ev.metaKey;
    if (!mod) {
      if (ev.key === "Escape") this.closeMenus();
      return;
    }
    const k = ev.key.toLowerCase();
    if (k === "z" && !ev.shiftKey) {
      ev.preventDefault();
      ev.stopImmediatePropagation();
      this.undo();
    } else if ((k === "z" && ev.shiftKey) || k === "y") {
      ev.preventDefault();
      ev.stopImmediatePropagation();
      this.redo();
    }
  }

  // ------------------------------------------------------------ data

  progress(on) {
    this.$("cl-progress").hidden = !on;
  }

  async refresh() {
    if (!this.source) return;
    const tok = ++this.tok;
    this.progress(true);
    this.renderToolbarState();
    try {
      const p = await post("/api/clean/preview", {
        source: this.source,
        steps: this.steps,
        upto: this.sel,
        affected: true,
        limit: PREVIEW_ROWS,
      });
      if (tok !== this.tok) return;
      this.preview = p;
      if (this.colSel && !p.columns.some((c) => c.name === this.colSel)) this.colSel = null;
      this.profile = null;
      this.suggestions = [];
      this.suggLoading = true;
      this.renderAll();
      this.progress(false);
      this.loadProfile(tok);
    } catch (e) {
      if (tok !== this.tok) return;
      this.progress(false);
      toast(e.message, "error");
    }
  }

  async loadProfile(tok) {
    const body = { source: this.source, steps: this.steps, upto: this.preview.shown_upto };
    const key = JSON.stringify([body.source, body.steps, body.upto]);
    this.profileKey = key;
    this.progress(true);
    const prof = post("/api/clean/profile", body);
    const sugg = post("/api/clean/suggest", body);
    try {
      const p = await prof;
      if (tok !== this.tok) return;
      this.profile = p;
      this.renderGrid();
      if (this.colSel) this.selectColumn(this.colSel);
      else this.renderProfile();
      this.progress(false);
    } catch (e) {
      if (tok === this.tok) {
        this.progress(false);
        toast(`Profiling failed: ${e.message}`, "error");
      }
    }
    try {
      const s = await sugg;
      if (tok !== this.tok) return;
      this.suggestions = s;
    } catch (_) {
      if (tok !== this.tok) return;
      this.suggestions = [];
    }
    this.suggLoading = false;
    this.renderFixes();
  }

  profFor(name) {
    return this.profile?.find((c) => c.column === name) || null;
  }

  async selectColumn(name) {
    this.colSel = name;
    this.root.querySelectorAll("th[data-col]").forEach((th) => th.classList.toggle("sel", th.dataset.col === name));
    const key = `${this.profileKey}|${name}`;
    if (this.detail.has(key)) {
      this.renderProfile();
      return;
    }
    this.renderProfile(true);
    const tok = this.tok;
    try {
      const d = await post("/api/clean/profile", {
        source: this.source,
        steps: this.steps,
        upto: this.preview.shown_upto,
        column: name,
      });
      this.detail.set(key, d);
      if (tok === this.tok && this.colSel === name) this.renderProfile();
    } catch (e) {
      toast(e.message, "error");
    }
  }

  // ------------------------------------------------------------ render

  renderAll() {
    this.renderToolbarState();
    this.renderGrid();
    this.renderStepsList();
    this.renderProfile();
    this.renderFixes();
  }

  renderToolbarState() {
    this.$("cl-undo").disabled = !this.history.length;
    this.$("cl-redo").disabled = !this.future.length;
    const title = this.queryName ? `Editing ${this.queryName}` : this.source ? `Clean ${this.source}` : "Clean";
    this.$("cl-title").textContent = title;
    this.$("cl-subtitle").textContent = this.queryName ? `from ${this.source}${this.dirty ? " · unsaved changes" : ""}` : this.dirty ? "unsaved changes" : "";
    this.$("cl-save").textContent = this.queryName ? "Save changes" : "Save as cleaned table";
    this.$("cl-steps-n").textContent = this.steps.length ? String(this.steps.length) : "";
  }

  renderStepsList() {
    this.$("cl-steps-n").textContent = this.steps.length ? String(this.steps.length) : "";
    const sel = this.preview ? (this.sel == null ? this.preview.steps.length - 1 : this.sel) : this.sel;
    renderSteps(this.$("cl-steps"), {
      source: this.source,
      sourceRows: this.preview?.source_rows,
      steps: this.steps,
      preview: this.preview,
      selected: sel,
      h: {
        onSelect: (i) => {
          this.sel = i === this.steps.length - 1 ? null : i;
          this.refresh();
        },
        onToggle: (i) => this.commit((s) => { s[i].enabled = s[i].enabled === false; return s; }, { select: this.sel }),
        onEdit: (i) => this.editStep(i),
        onDelete: (i) => this.commit((s) => { s.splice(i, 1); return s; }),
        onMove: (from, to) => this.commit((s) => { const [m] = s.splice(from, 1); s.splice(to, 0, m); return s; }),
      },
    });
  }

  renderFixes() {
    const n = this.suggestions.length;
    this.$("cl-fixes-n").textContent = n ? String(n) : "";
    this.$("cl-fixes-n").classList.toggle("hot", n > 0);
    renderSuggestions(this.$("cl-fixes"), this.suggestions, {
      loading: this.suggLoading,
      onApply: (s) => this.addStep({ ...s.step }),
      onReview: (s) => this.reviewSuggestion(s),
      onApplyAll: () => {
        const safe = this.suggestions.filter(isSafeSuggestion).map((s) => ({ ...s.step }));
        if (!safe.length) {
          toast("No safe fixes to apply");
          return;
        }
        this.commit((st) => [...st, ...safe]);
        toast(`Applied ${safe.length} fix${safe.length === 1 ? "" : "es"}`);
      },
    });
  }

  renderProfile(loading = false) {
    const root = this.$("cl-profile");
    const name = this.colSel;
    if (!name) {
      renderProfilePanel(root, null, null);
      return;
    }
    const d = this.detail.get(`${this.profileKey}|${name}`);
    renderProfilePanel(root, name, loading && !d ? null : d || this.profFor(name) || null);
  }

  renderGrid() {
    const wrap = this.$("cl-grid-wrap");
    const banner = this.$("cl-banner");
    const p = this.preview;
    if (!p) {
      wrap.innerHTML = `<div class="cl-empty">${this.source ? "Loading preview..." : "Choose a table, then Clean."}</div>`;
      return;
    }
    // banner: failed step / viewing an earlier step
    const err = p.error;
    if (err) {
      banner.hidden = false;
      banner.className = "cl-banner error";
      banner.textContent = `Step ${err.index + 1} (${stepTitle(this.steps[err.index] || {})}) failed: ${err.message}. Showing data before it.`;
    } else if (p.warnings?.length) {
      banner.hidden = false;
      banner.className = "cl-banner error";
      banner.textContent = p.warnings.join(" · ");
    } else if (p.upto < p.steps.length - 1) {
      const s = p.upto < 0 ? "the source" : `step ${p.upto + 1}: ${stepTitle(this.steps[p.upto] || {})}`;
      banner.hidden = false;
      banner.className = "cl-banner info";
      banner.textContent = `Viewing data as of ${s}. Changed cells are highlighted. Later steps are not shown.`;
    } else banner.hidden = true;

    const cols = p.columns;
    const numeric = cols.map((c) => kindOf(c.type) === "number");
    let h = `<table class="cl-grid"><thead><tr><th class="cl-rn" aria-label="Row"></th>`;
    cols.forEach((c, i) => {
      h += `<th data-col="${esc(c.name)}" class="${c.new ? "newcol" : ""}${c.name === this.colSel ? " sel" : ""}"><div class="cl-th"><div class="cl-th-top"><span class="cl-th-slot" data-slot="t${i}"></span><span class="cl-th-name" title="${esc(c.name)}">${esc(c.name)}</span>${c.new ? '<span class="cl-new">new</span>' : ""}<button type="button" class="cl-iconbtn" data-act="col-menu" aria-label="Column actions for ${esc(c.name)}" title="Column actions">⋮</button></div><div class="cl-th-slot" data-slot="q${i}"></div></div></th>`;
    });
    h += `</tr></thead><tbody>`;
    const changed = p.changed;
    const newSet = new Set(cols.map((c, i) => (c.new ? i : -1)));
    p.rows.forEach((r, ri) => {
      h += `<tr><td class="cl-rn">${ri + 1}</td>`;
      const ch = changed?.[ri];
      for (let i = 0; i < cols.length; i++) {
        const hit = ch?.find((x) => x[0] === i);
        let cls = numeric[i] ? "num" : "";
        let title = "";
        if (hit) {
          cls += " chg";
          title = ` title="was: ${esc(hit[1] == null ? "null" : hit[1])}"`;
        } else if (newSet.has(i)) cls += " newc";
        h += `<td class="${cls}"${title}>${fmtCell(r[i], numeric[i])}</td>`;
      }
      h += `</tr>`;
    });
    h += `</tbody></table>`;
    const scroll = wrap.scrollTop;
    const left = wrap.scrollLeft;
    wrap.innerHTML = h;
    wrap.scrollTop = scroll;
    wrap.scrollLeft = left;
    cols.forEach((c, i) => {
      const prof = this.profFor(c.name);
      wrap.querySelector(`[data-slot="t${i}"]`)?.replaceWith(typeBadge(c, prof));
      wrap.querySelector(`[data-slot="q${i}"]`)?.replaceWith(qualityBar(prof));
    });
    const shown = p.rows.length;
    const total = p.row_count;
    const stp = p.steps[p.shown_upto];
    const parts = [`${Number(total).toLocaleString()} rows × ${cols.length} columns`];
    if (shown < total) parts.push(`showing first ${Number(shown).toLocaleString()}`);
    if (p.shown_upto >= 0 && p.affected != null && p.changed) parts.push(`${Number(p.affected).toLocaleString()} rows changed by this step`);
    if (stp && stp.rows_removed) parts.push(`${Number(stp.rows_removed).toLocaleString()} rows removed by this step`);
    if (this.steps.length) parts.push(`${Number(p.source_rows).toLocaleString()} rows in source`);
    this.$("cl-status").textContent = parts.join("  ·  ");
  }

  // ------------------------------------------------------------ forms

  openForm(op, { defaults = {}, step = null, index = null, submitLabel } = {}) {
    if (!this.preview) {
      toast("The preview is still loading");
      return;
    }
    const editing = index != null;
    const base = this.steps;
    const o = {
      op,
      step,
      defaults,
      columns: this.formColumnsFor(),
      submitLabel,
      preview: async (cand) => {
        const steps = editing ? base.map((s, i) => (i === index ? cand : s)) : [...base, cand];
        return post("/api/clean/preview", { source: this.source, steps, upto: editing ? index : steps.length - 1, affected: true, limit: 60 });
      },
      onSubmit: (s) => {
        if (editing) this.commit((st) => { st[index] = s; return st; }, { select: null });
        else this.addStep(s);
      },
      onSimilar: (s) => this.mergeSimilar(s.column, s.mapping),
    };
    o.typeHint = (c) => {
      const p = this.profFor(c);
      if (p?.inferred_type === "date" && p.kind === "text") return { to: p.date_format?.includes("%H") ? "datetime" : "date", format: p.date_format || "" };
      if (p?.inferred_type === "number" && p.kind === "text") return { to: p.integral ? "integer" : "number", format: "", decimal: p.decimal_open ? "" : p.decimal || "" };
      if (p?.inferred_type === "boolean" && p.kind === "text") return { to: "boolean", format: "" };
      return {};
    };
    if (op === "change_type" && !step) Object.assign(o.defaults, o.typeHint(defaults.column || this.columns[0]?.name || ""));
    openStepForm(o);
  }

  /** Columns offered in forms: those of the data currently shown. */
  formColumnsFor() {
    return this.columns;
  }

  editStep(i) {
    const s = this.steps[i];
    this.openForm(s.op, { step: s, index: i });
  }

  reviewSuggestion(s) {
    if (s.kind === "near_duplicates" || s.kind === "mixed_case") {
      openMergeDialog({
        column: s.column,
        clusters: s.detail.clusters,
        onApply: (mapping) => this.addStep({ op: "standardize", column: s.column, mapping }),
      });
      return;
    }
    this.openForm(s.step.op, { step: s.step, submitLabel: "Add step" });
  }

  async mergeSimilar(column, existing) {
    try {
      const d = await post("/api/clean/profile", {
        source: this.source,
        steps: this.steps,
        upto: this.preview?.shown_upto,
        column,
      });
      openMergeDialog({
        column,
        clusters: d.clusters || [],
        onApply: (mapping) => this.addStep({ op: "standardize", column, mapping: { ...(existing || {}), ...mapping } }),
      });
    } catch (e) {
      toast(e.message, "error");
    }
  }

  // ------------------------------------------------------------ save

  openSave() {
    if (!this.source || !this.preview) return;
    if (this.preview.error) {
      toast(`Fix step ${this.preview.error.index + 1} first: ${this.preview.error.message}`, "error");
      return;
    }
    const before = this.preview.source_rows;
    const last = this.preview.steps.length ? this.preview.steps[this.preview.steps.length - 1].rows_after : before;
    const dlg = el("dialog", "modal-dialog cl-dialog cl-save");
    dlg.setAttribute("aria-label", "Save as cleaned table");
    const name = this.queryName || `${this.source}_clean`;
    dlg.innerHTML = `
      <div class="modal-header"><h2>Save as cleaned table</h2><button type="button" class="btn btn-ghost btn-sm" data-act="close" aria-label="Close">✕</button></div>
      <div class="modal-body cl-form-body">
        <div class="cl-field"><label class="field-label" for="cl-save-name">Table name</label><input class="input" id="cl-save-name" spellcheck="false" autocomplete="off"></div>
        <div class="cl-field"><span class="field-label">Store as</span>
          <label class="cl-radio"><input type="radio" name="cl-mat" value="view" checked><span><strong>Live view</strong><small>Always reflects the source table. Instant, no copy.</small></span></label>
          <label class="cl-radio"><input type="radio" name="cl-mat" value="table"><span><strong>Materialised snapshot</strong><small>Writes a Parquet file now. Fastest to query, does not follow source changes.</small></span></label>
        </div>
        <div class="cl-counts"><div><small>Before</small><strong>${Number(before).toLocaleString()}</strong><span>rows</span></div><div class="cl-arrow">→</div><div><small>After</small><strong>${Number(last ?? 0).toLocaleString()}</strong><span>rows</span></div><div class="cl-counts-note muted">${this.steps.filter((s) => s.enabled !== false).length} active step${this.steps.filter((s) => s.enabled !== false).length === 1 ? "" : "s"}. The raw data is never modified.</div></div>
        ${(this.preview.warnings || []).map((w) => `<div class="cl-prev-err">${esc(w)}</div>`).join("")}
        <div class="cl-prev-err" id="cl-save-err" hidden></div>
      </div>
      <div class="modal-footer"><button type="button" class="btn btn-secondary" data-act="close">Cancel</button><button type="button" class="btn btn-primary" id="cl-save-ok">Save</button></div>`;
    document.body.appendChild(dlg);
    const input = dlg.querySelector("#cl-save-name");
    input.value = name;
    if (this.queryName) dlg.querySelector("input[value=" + (this.currentMaterialized ? "table" : "view") + "]").checked = true;
    dlg.addEventListener("click", (ev) => {
      if (ev.target.closest("[data-act=close]")) dlg.close();
    });
    const ok = dlg.querySelector("#cl-save-ok");
    const save = async () => {
      const n = input.value.trim();
      const errEl = dlg.querySelector("#cl-save-err");
      errEl.hidden = true;
      ok.disabled = true;
      try {
        const res = await apiFetch(`/api/queries/${encodeURIComponent(n)}`, {
          method: "PUT",
          body: JSON.stringify({
            source: this.source,
            steps: this.steps,
            materialize: dlg.querySelector("input[name=cl-mat]:checked").value === "table",
          }),
        });
        this.queryName = n;
        this.dirty = false;
        this.currentMaterialized = res.materialized;
        dlg.close();
        this.renderToolbarState();
        toast(`Saved ${n}: ${Number(res.rows_before).toLocaleString()} rows → ${Number(res.rows_after).toLocaleString()} rows`);
        this.hooks.onSaved?.(n, res);
      } catch (e) {
        errEl.textContent = e.message;
        errEl.hidden = false;
        ok.disabled = false;
      }
    };
    ok.addEventListener("click", save);
    input.addEventListener("keydown", (ev) => {
      if (ev.key === "Enter") save();
    });
    dlg.addEventListener("close", () => dlg.remove());
    dlg.showModal();
    input.select();
  }

  async deleteQuery(name) {
    const ok = await confirmDialog({
      title: `Delete cleaned table "${name}"?`,
      message: "Removes the cleaning steps and the table. The source data is not touched.",
      confirmLabel: "Delete",
    });
    if (!ok) return false;
    await apiFetch(`/api/queries/${encodeURIComponent(name)}`, { method: "DELETE" });
    if (this.queryName === name) {
      this.queryName = null;
      this.source = null;
      this.preview = null;
    }
    return true;
  }
}
