// Continuous virtual-scroll data grid. The whole table scrolls (no paging): rows are fetched from
// the server in 500-row blocks around the viewport and cached (LRU), the scroll height is virtual
// (scaled past ~8M px so 50M-row tables still fit the browser's limit), and a row scrubber plus
// Cmd/Ctrl+G jump anywhere. Columns auto-size from the first block; numbers use one rule per
// column (compact 1.36 T for magnitudes, fixed decimals otherwise) and are never cut off.

import { apiFetch, formatCell, formatWith, isNumericType } from "./api.js";
import { warningBox } from "./ui.js";
import { columnNumberFormat, formatFull, formatWithRule, isYearLikeColumn, typeInfo } from "./format.js";

const BLOCK = 500;
const MAX_BLOCKS = 48; // ~24k cached rows
const OVERSCAN = 6;
const MAX_SCROLL_PX = 8_000_000;
const ROWNUM_MIN = 56;

function rowHeight() {
  const v = parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--row-h"));
  return Number.isFinite(v) && v > 0 ? v : 32;
}

let measureCtx = null;
function textWidth(text, font) {
  if (!measureCtx) measureCtx = document.createElement("canvas").getContext("2d");
  measureCtx.font = font;
  return measureCtx.measureText(text).width;
}

export class VirtualGrid {
  constructor(mountEl, { onColumnMenu, onMetaChange, onCellActivate, onAddCalc, onPosition }) {
    this.mount = mountEl;
    this.onColumnMenu = onColumnMenu;
    this.onMetaChange = onMetaChange;
    this.onCellActivate = onCellActivate;
    this.onAddCalc = onAddCalc;
    this.onPosition = onPosition;
    this.calcCols = new Set();
    this.active = { r: 0, c: 0 }; // r is an absolute row index
    this._focusPending = false;

    this.table = null;
    this.columns = [];
    this.formats = {};
    this.rules = [];
    this.rows = []; // first block: a sample used by suggestions
    this.blocks = new Map();
    this.pending = new Set();
    this.gen = 0;
    this.totalRows = 0;
    this.filteredRows = 0;
    this.sortCol = null;
    this.sortDir = "asc";
    this.filters = [];
    this.colWidths = [];
    this.reqSeq = 0;
    this.rowH = rowHeight();

    this._onScroll = () => {
      this._renderVisibleRows();
      this._scheduleFetch();
      this._showScrubLabel();
    };
    this.mount.addEventListener("scroll", this._onScroll, { passive: true });
    this._ro = new ResizeObserver(() => {
      this._renderVisibleRows();
      this._syncPager();
    });
    this._ro.observe(this.mount);
    this.mount.addEventListener("keydown", (ev) => this._onKeyDown(ev));
  }

  // ------------------------------------------------------------------ paging / jump helpers
  prevPage() {
    if (!this.filteredRows) return;
    const step = Math.max(1, this.visibleRows - 1);
    this.jumpToRow(Math.max(0, this.firstVisibleRow - step));
  }

  nextPage() {
    if (!this.filteredRows) return;
    const step = Math.max(1, this.visibleRows - 1);
    this.jumpToRow(Math.min(Math.max(0, this.filteredRows - 1), this.firstVisibleRow + step));
  }

  /** Failed calculated rows, as text above the grid. */
  _showWarnings(warnings) {
    this.warnEl?.remove();
    this.warnEl = warningBox(warnings);
    if (this.warnEl) this.mount.before(this.warnEl);
  }

  _syncPager() {
    const ind = document.getElementById("page-indicator");
    const prev = document.getElementById("page-prev");
    const next = document.getElementById("page-next");
    if (!ind && !prev && !next) return;
    const total = this.filteredRows || 0;
    const first = Math.min(Math.max(0, this.firstVisibleRow), Math.max(0, total - 1));
    const start = total === 0 ? 0 : first + 1;
    const end = total === 0 ? 0 : Math.min(total, first + Math.max(1, this.visibleRows));
    if (ind) {
      ind.textContent = total === 0 ? "Rows 0 of 0" : `Rows ${start.toLocaleString()}–${end.toLocaleString()} of ${total.toLocaleString()}`;
      if (!ind.dataset.jumpBound) {
        ind.dataset.jumpBound = "1";
        ind.title = "Scroll smoothly to load rows, or press Cmd/Ctrl+G to jump to a row";
      }
    }
    if (prev) prev.disabled = first <= 0;
    if (next) next.disabled = end >= total;
  }

  // ------------------------------------------------------------------ geometry
  get _viewH() {
    return Math.max(this.rowH, (this.mount.clientHeight || 500) - 36);
  }

  get _contentH() {
    return Math.min(this.filteredRows * this.rowH, MAX_SCROLL_PX);
  }

  get _scaled() {
    return this.filteredRows * this.rowH > MAX_SCROLL_PX;
  }

  /** Fractional row index at the top of the viewport for a scrollTop. */
  _rowAt(scrollTop) {
    if (!this._scaled) return scrollTop / this.rowH;
    const maxTop = Math.max(1, this._contentH - this._viewH);
    const maxRow = Math.max(0, this.filteredRows - this._viewH / this.rowH);
    return (Math.min(scrollTop, maxTop) / maxTop) * maxRow;
  }

  _scrollTopFor(row) {
    if (!this._scaled) return row * this.rowH;
    const maxTop = Math.max(1, this._contentH - this._viewH);
    const maxRow = Math.max(1, this.filteredRows - this._viewH / this.rowH);
    return (Math.min(row, maxRow) / maxRow) * maxTop;
  }

  get visibleRows() {
    return Math.max(1, Math.floor(this._viewH / this.rowH));
  }

  get firstVisibleRow() {
    return Math.floor(this._rowAt(this.mount.scrollTop));
  }

  // ------------------------------------------------------------------ keyboard
  _gridHasFocus() {
    return this._bodyEl && this._bodyEl.contains(document.activeElement);
  }

  _onKeyDown(ev) {
    const cell = ev.target.closest && ev.target.closest(".vgrid-cell[data-c]");
    if (!cell || !this.filteredRows) return;
    const nr = this.filteredRows;
    const nc = this.columns.length;
    const page = Math.max(1, this.visibleRows - 1);
    let { r, c } = this.active;
    switch (ev.key) {
      case "ArrowDown": r += 1; break;
      case "ArrowUp": r -= 1; break;
      case "ArrowRight": c += 1; break;
      case "ArrowLeft": c -= 1; break;
      case "PageDown": r += page; break;
      case "PageUp": r -= page; break;
      case "Home": if (ev.ctrlKey || ev.metaKey) r = 0; c = 0; break;
      case "End": if (ev.ctrlKey || ev.metaKey) r = nr - 1; c = nc - 1; break;
      case "Enter":
      case " ": {
        ev.preventDefault();
        if (this.onCellActivate) {
          const v = this.valueAt(this.active.r, this.active.c);
          this.onCellActivate(v === null || v === undefined ? "" : String(v), this.columns[this.active.c], this.active.r);
        }
        return;
      }
      case "g":
      case "G": {
        if (ev.ctrlKey || ev.metaKey) {
          ev.preventDefault();
          const raw = window.prompt?.(`Jump to row (1 – ${nr.toLocaleString()}):`, String(this.active.r + 1));
          const n = raw !== null && raw !== undefined ? parseInt(String(raw).replace(/,/g, ""), 10) : NaN;
          if (Number.isFinite(n) && n >= 1) this.jumpToRow(n - 1);
          return;
        }
        return;
      }
      default: return;
    }
    ev.preventDefault();
    this.active = { r: Math.max(0, Math.min(nr - 1, r)), c: Math.max(0, Math.min(nc - 1, c)) };
    this._scrollActiveIntoView();
    this._focusPending = true;
    this._renderVisibleRows();
    this._scheduleFetch();
    this._emitPosition();
  }

  _scrollActiveIntoView() {
    const first = this._rowAt(this.mount.scrollTop);
    const rows = this.visibleRows;
    if (this.active.r < first) this.mount.scrollTop = this._scrollTopFor(this.active.r);
    else if (this.active.r >= first + rows - 0.5) this.mount.scrollTop = this._scrollTopFor(this.active.r - rows + 1);
  }

  /** Scroll so `row` (0-based) is at the top, make it active and focus it. */
  jumpToRow(row) {
    if (!this.filteredRows) return;
    const r = Math.max(0, Math.min(this.filteredRows - 1, Math.floor(row)));
    this.active = { r, c: Math.min(this.active.c, Math.max(0, this.columns.length - 1)) };
    this.mount.scrollTop = this._scrollTopFor(r);
    this._focusPending = true;
    this._renderVisibleRows();
    this._scheduleFetch(true);
    this._emitPosition();
  }

  valueAt(r, c) {
    const b = this.blocks.get(Math.floor(r / BLOCK));
    return b ? b[r % BLOCK]?.[c] : undefined;
  }

  // ------------------------------------------------------------------ loading
  async loadTable(tableName, resetState = true) {
    this.table = tableName;
    if (resetState) {
      this.sortCol = null;
      this.sortDir = "asc";
      this.filters = [];
      this.active = { r: 0, c: 0 };
      this.mount.scrollTop = 0;
    }
    await this.fetchPage();
  }

  setCalcColumns(names) {
    this.calcCols = new Set((names || []).map((n) => String(n).toLowerCase()));
    if (this._bodyEl && this.columns.length) {
      this._renderSkeleton();
      this._renderVisibleRows();
    }
  }

  isCalc(name) {
    return this.calcCols.has(String(name).toLowerCase());
  }

  _resetView() {
    this.active = { r: 0, c: this.active.c };
    this.mount.scrollTop = 0;
  }

  setSort(col, dir) {
    this.sortCol = col;
    this.sortDir = dir || "asc";
    this._resetView();
    return this.fetchPage();
  }

  setFilter(column, op, value) {
    this.filters = this.filters.filter((f) => f.column !== column);
    if (op) this.filters.push({ column, op, value: value ?? null });
    this._resetView();
    return this.fetchPage();
  }

  clearFilter(column) {
    this.filters = this.filters.filter((f) => f.column !== column);
    this._resetView();
    return this.fetchPage();
  }

  _renderLoading() {
    this.mount.innerHTML = "";
    const box = document.createElement("div");
    box.className = "grid-skeleton";
    box.setAttribute("aria-busy", "true");
    box.setAttribute("aria-label", "Loading table");
    for (let i = 0; i < 8; i++) {
      const line = document.createElement("div");
      line.className = `skeleton-line ${i % 3 === 0 ? "w-60" : i % 3 === 1 ? "" : "w-40"}`;
      box.appendChild(line);
    }
    this.mount.appendChild(box);
  }

  _body(offset, limit) {
    return JSON.stringify({
      offset,
      limit,
      sort_col: this.sortCol,
      sort_dir: this.sortDir,
      filters: this.filters.filter((f) => f.op !== "criteria"),
      criteria: this.filters.filter((f) => f.op === "criteria").map((f) => ({ column: f.column, text: f.value ?? "" })),
    });
  }

  /** (Re)load from the top of the current window: drops the cache, fetches the block in view. */
  async fetchPage() {
    if (!this.table) {
      this._showWarnings(null);
      this.renderEmpty();
      return;
    }
    if (!this._bodyEl || !this.mount.contains(this._bodyEl)) this._renderLoading();
    const seq = ++this.reqSeq;
    this.gen += 1;
    const gen = this.gen;
    const startBlock = Math.floor(Math.max(0, this.firstVisibleRow) / BLOCK);
    const data = await apiFetch(`/api/tables/${encodeURIComponent(this.table)}/rows`, {
      method: "POST",
      body: this._body(startBlock * BLOCK, BLOCK),
    });
    if (seq !== this.reqSeq || gen !== this.gen) return;

    this.rowH = rowHeight();
    this.columns = data.columns || [];
    this.totalRows = data.total_rows ?? 0;
    this.filteredRows = data.filtered_rows ?? 0;
    this._showWarnings(data.warnings);
    this.blocks = new Map();
    this.pending = new Set();
    const rows = data.rows || [];
    if (rows.length || this.filteredRows === 0) this.blocks.set(startBlock, rows);
    this.rows = rows;
    this.yearLike = this.columns.map((c, i) => isYearLikeColumn(c, rows, i));
    this.rules = this.columns.map((c, i) =>
      isNumericType(c.type) ? columnNumberFormat(rows.map((r) => r[i]), { integer: /INT/i.test(c.type) }) : null
    );
    this._autoSize();

    this._renderSkeleton();
    if (this.mount.scrollTop > this._contentH) this.mount.scrollTop = 0;
    this._renderVisibleRows();
    this._scheduleFetch(true);
    this._emitPosition();

    if (this.onMetaChange) {
      const first = this.firstVisibleRow;
      const visible = Math.min(this.visibleRows, Math.max(0, this.filteredRows - first));
      this.onMetaChange({
        table: this.table,
        columns: this.columns,
        totalRows: this.totalRows,
        filteredRows: this.filteredRows,
        offset: first,
        pageSize: this.visibleRows,
        rowCount: visible,
        sortCol: this.sortCol,
        sortDir: this.sortDir,
        filters: this.filters,
      });
    }
    this._syncPager();
  }

  _scheduleFetch(now = false) {
    clearTimeout(this._fetchTimer);
    if (now) this._ensureBlocks();
    else this._fetchTimer = setTimeout(() => this._ensureBlocks(), 40);
  }

  _ensureBlocks() {
    if (!this.table || !this.filteredRows) return;
    const first = Math.floor(this._rowAt(this.mount.scrollTop));
    const last = Math.min(this.filteredRows - 1, first + this.visibleRows + OVERSCAN);
    const want = new Set();
    for (let b = Math.floor(Math.max(0, first - OVERSCAN) / BLOCK); b <= Math.floor(last / BLOCK); b++) want.add(b);
    // Seamlessly prefetch the next chunk when approaching the bottom of the current block
    const lookahead = Math.max(this.visibleRows * 2, Math.floor(BLOCK / 2));
    const nextB = Math.floor((last + lookahead) / BLOCK);
    if (nextB * BLOCK < this.filteredRows) want.add(nextB);
    const prevB = Math.floor(Math.max(0, first - lookahead) / BLOCK);
    if (prevB >= 0) want.add(prevB);
    for (const b of want) {
      if (this.blocks.has(b)) {
        const rows = this.blocks.get(b);
        this.blocks.delete(b);
        this.blocks.set(b, rows); // LRU touch
      } else if (!this.pending.has(b)) this._fetchBlock(b);
    }
  }

  async _fetchBlock(b) {
    const gen = this.gen;
    this.pending.add(b);
    try {
      const data = await apiFetch(`/api/tables/${encodeURIComponent(this.table)}/rows`, {
        method: "POST",
        body: this._body(b * BLOCK, BLOCK),
      });
      if (gen !== this.gen) return;
      this.blocks.set(b, data.rows || []);
      while (this.blocks.size > MAX_BLOCKS) this.blocks.delete(this.blocks.keys().next().value);
      if ((data.filtered_rows ?? this.filteredRows) !== this.filteredRows) {
        this.filteredRows = data.filtered_rows;
        this._bodyEl.style.height = `${Math.max(this._contentH, this.rowH)}px`;
      }
      this._renderVisibleRows();
    } catch (_) {
      // a failed block stays a placeholder; scrolling retries it
    } finally {
      if (gen === this.gen) this.pending.delete(b);
    }
  }

  renderEmpty(title = "No table selected", desc = "Import a CSV, TSV, Parquet, XLSX or JSON file from the sidebar to explore it here.") {
    this.mount.innerHTML = "";
    this._bodyEl = null;
    const box = document.createElement("div");
    box.className = "empty-state";
    const h3 = document.createElement("h3");
    h3.textContent = title;
    const p = document.createElement("p");
    p.textContent = desc;
    box.append(h3, p);
    this.mount.appendChild(box);
  }

  // ------------------------------------------------------------------ sizing
  /** Fit each column to its header and the formatted values of the first block (capped for text). */
  _autoSize() {
    const cs = getComputedStyle(document.documentElement);
    const family = cs.getPropertyValue("--font-sans") || "sans-serif";
    const cellPx = parseFloat(cs.getPropertyValue("--grid-fs")) || 13;
    const cellFont = `${cellPx}px ${family}`;
    const headFont = `600 12px ${family}`;
    const sample = this.rows.slice(0, 200);
    this.colWidths = this.columns.map((col, i) => {
      const numeric = isNumericType(col.type);
      const ti = typeInfo(col.type);
      // header: name + type badge pill + padding + sort arrow
      const badgeW = textWidth(ti.label, `600 12px ${family}`) + 18;
      let w = textWidth(col.name, headFont) + badgeW + 38 + (this.isCalc(col.name) ? 24 : 0);
      for (const row of sample) {
        const v = row[i];
        if (v === null || v === undefined) continue;
        const t = numeric ? this._formatValue(v, i, true) : formatCell(v, false);
        const tw = textWidth(t, cellFont) + 28;
        if (tw > w) w = tw;
      }
      const cap = numeric ? 420 : 360;
      return Math.ceil(Math.max(84, Math.min(cap, w)));
    });
    const maxRow = String(Math.max(1, this.filteredRows));
    this.rownumW = Math.max(ROWNUM_MIN, Math.ceil(textWidth(Number(maxRow).toLocaleString(), `12px ${family}`) + 24));
  }

  // ------------------------------------------------------------------ rendering
  _renderSkeleton() {
    this.mount.innerHTML = "";
    const totalWidth = this.rownumW + this.colWidths.reduce((a, b) => a + b, 0) + 48;

    const wrap = document.createElement("div");
    wrap.className = "vgrid-table";
    wrap.setAttribute("role", "grid");
    wrap.setAttribute("aria-label", `${this.table} data, ${this.filteredRows.toLocaleString()} rows`);
    wrap.setAttribute("aria-rowcount", String(this.filteredRows + 1));
    wrap.setAttribute("aria-colcount", String(this.columns.length));
    this.active = {
      r: Math.min(this.active.r, Math.max(0, this.filteredRows - 1)),
      c: Math.min(this.active.c, Math.max(0, this.columns.length - 1)),
    };
    wrap.style.width = `${totalWidth}px`;
    wrap.style.setProperty("--rownum-w", `${this.rownumW}px`);

    const header = document.createElement("div");
    header.className = "vgrid-header";
    header.setAttribute("role", "row");
    header.setAttribute("aria-rowindex", "1");

    const rn = document.createElement("div");
    rn.className = "vgrid-hcell vgrid-hcell-rownum";
    rn.setAttribute("role", "columnheader");
    rn.setAttribute("aria-label", "Row number");
    rn.textContent = "#";
    header.appendChild(rn);

    this.columns.forEach((col, i) => {
      const ti = typeInfo(col.type);
      const cell = document.createElement("div");
      cell.className = "vgrid-hcell";
      if (isNumericType(col.type)) cell.classList.add("num");
      const isCalc = this.isCalc(col.name);
      if (isCalc) cell.classList.add("calc");
      cell.style.width = `${this.colWidths[i]}px`;
      cell.setAttribute("role", "columnheader");
      cell.setAttribute("aria-colindex", String(i + 1));
      cell.setAttribute("tabindex", "0");
      cell.setAttribute("aria-haspopup", "menu");
      const sorted = this.sortCol && this.sortCol.toLowerCase() === col.name.toLowerCase();
      cell.setAttribute("aria-sort", sorted ? (this.sortDir === "desc" ? "descending" : "ascending") : "none");
      const rule = this.rules[i];
      const ruleTxt = rule?.kind === "compact" ? ", shown in compact notation (k, M, B, T)" : "";
      cell.setAttribute("aria-label", `${col.name}, ${ti.label} column${isCalc ? ", calculated" : ""}${ruleTxt}. Press Enter for sort, filter and stats`);
      cell.title = `${col.name} (${ti.label} · ${col.type})${ruleTxt}. Click for sort, filter and stats`;

      const nameSpan = document.createElement("span");
      nameSpan.className = "vgrid-hcell-name";
      nameSpan.textContent = col.name;
      if (isCalc) {
        const fx = document.createElement("span");
        fx.className = "hcell-fx";
        fx.textContent = "fx";
        fx.title = "Calculated column";
        cell.dataset.calc = "1";
        cell.appendChild(fx);
      }

      const meta = document.createElement("span");
      meta.className = "vgrid-hcell-meta";
      if (sorted) {
        const s = document.createElement("span");
        s.className = "sort-indicator";
        s.setAttribute("aria-hidden", "true");
        s.textContent = this.sortDir === "desc" ? "↓" : "↑";
        meta.appendChild(s);
      }
      const ty = document.createElement("span");
      ty.className = `type-tag type-${ti.key}`;
      ty.setAttribute("aria-hidden", "true");
      ty.textContent = ti.label;
      meta.appendChild(ty);

      cell.append(nameSpan, meta);
      const openMenu = (ev) => {
        ev.stopPropagation();
        if (this.onColumnMenu) this.onColumnMenu(col, cell.getBoundingClientRect());
      };
      cell.addEventListener("click", openMenu);
      cell.addEventListener("keydown", (ev) => {
        if (ev.key === "Enter" || ev.key === " ") {
          ev.preventDefault();
          openMenu(ev);
        }
      });
      header.appendChild(cell);
    });

    if (this.onAddCalc) {
      const add = document.createElement("button");
      add.type = "button";
      add.className = "vgrid-hcell vgrid-hcell-add";
      add.id = "grid-add-calc";
      add.textContent = "+";
      add.title = "Add calculated column";
      add.setAttribute("aria-label", "Add calculated column");
      add.addEventListener("click", (ev) => {
        ev.stopPropagation();
        this.onAddCalc();
      });
      header.appendChild(add);
    }

    const body = document.createElement("div");
    body.className = "vgrid-body";
    body.style.height = `${Math.max(this._contentH, this.rowH)}px`;

    this._bodyEl = body;
    wrap.append(header, body);
    this.mount.appendChild(wrap);
  }

  /** Display text: year columns ungrouped, explicit formats win, else the column's number rule. */
  _formatValue(val, c, numeric) {
    if (!numeric || typeof val !== "number") return formatCell(val, numeric);
    const fmt = this.formats[this.columns[c].name];
    const yearLike = this.yearLike?.[c] && (!fmt || fmt.kind === "number" || fmt.kind === undefined);
    if (yearLike) return String(val);
    return formatWith(val, fmt) || formatWithRule(val, this.rules[c]);
  }

  setFormats(map) {
    this.formats = map || {};
    if (this._bodyEl && this.columns.length) {
      this._autoSize();
      this._renderSkeleton();
      this._renderVisibleRows();
    }
  }

  _renderVisibleRows() {
    if (!this._bodyEl || !this.columns.length) return;
    const scrollTop = this.mount.scrollTop;
    const viewH = this._viewH;
    const rowF = this._rowAt(scrollTop);
    const first = Math.floor(rowF);
    const frac = (rowF - first) * this.rowH;
    const start = Math.max(0, first - OVERSCAN);
    const end = Math.min(this.filteredRows, first + Math.ceil(viewH / this.rowH) + OVERSCAN + 1);

    const hadFocus = this._focusPending || this._gridHasFocus();
    this._focusPending = false;
    let focusEl = null;
    const frag = document.createDocumentFragment();
    const numericCols = this.columns.map((c) => isNumericType(c.type));

    for (let r = start; r < end; r++) {
      const block = this.blocks.get(Math.floor(r / BLOCK));
      const rowData = block ? block[r % BLOCK] : undefined;
      const rowEl = document.createElement("div");
      rowEl.className = "vgrid-row";
      const y = this._scaled ? scrollTop - frac + (r - first) * this.rowH : r * this.rowH;
      rowEl.style.transform = `translateY(${y}px)`;
      rowEl.setAttribute("role", "row");
      rowEl.setAttribute("aria-rowindex", String(r + 2));
      if (!rowData) {
        rowEl.classList.add("loading");
        rowEl.setAttribute("aria-busy", "true");
      }

      const rn = document.createElement("div");
      rn.className = "vgrid-cell rownum";
      rn.setAttribute("role", "rowheader");
      rn.textContent = (r + 1).toLocaleString();
      rowEl.appendChild(rn);

      for (let c = 0; c < this.columns.length; c++) {
        const cell = document.createElement("div");
        cell.className = "vgrid-cell";
        if (numericCols[c]) cell.classList.add("num");
        cell.style.width = `${this.colWidths[c]}px`;
        cell.setAttribute("role", "gridcell");
        cell.setAttribute("aria-colindex", String(c + 1));
        cell.dataset.r = String(r);
        cell.dataset.c = String(c);
        const isActive = r === this.active.r && c === this.active.c;
        cell.tabIndex = isActive ? 0 : -1;
        if (isActive) {
          cell.classList.add("active-cell");
          focusEl = cell;
        }
        if (!rowData) {
          cell.appendChild(this._textSpan(""));
        } else {
          const val = rowData[c];
          if (val === null || val === undefined) {
            cell.classList.add("null-val");
            cell.appendChild(this._textSpan("null"));
          } else {
            const text = this._formatValue(val, c, numericCols[c]);
            cell.appendChild(this._textSpan(text));
            // the full value (not the compact one) is the tooltip
            cell.title = numericCols[c] && typeof val === "number" && !this.yearLike?.[c] ? formatFull(val) : text;
          }
        }
        rowEl.appendChild(cell);
      }
      frag.appendChild(rowEl);
    }

    this._bodyEl.replaceChildren(frag);
    if (hadFocus && focusEl) focusEl.focus({ preventScroll: true });
  }

  _textSpan(text) {
    const span = document.createElement("span");
    span.className = "vgrid-text";
    span.textContent = text;
    return span;
  }

  _bindDelegates() {
    if (this._delegated || !this.mount) return;
    this._delegated = true;
    const pick = (ev) => {
      const cell = ev.target.closest && ev.target.closest(".vgrid-cell[data-c]");
      if (!cell) return;
      this.active = { r: Number(cell.dataset.r), c: Number(cell.dataset.c) };
      this._emitPosition();
    };
    this.mount.addEventListener("mousedown", pick);
    this.mount.addEventListener("focusin", pick);
  }

  _emitPosition() {
    this._bindDelegates();
    if (!this.onPosition) return;
    const col = this.columns[this.active.c];
    const v = this.valueAt(this.active.r, this.active.c);
    const numeric = col && isNumericType(col.type) && typeof v === "number";
    this.onPosition({
      row: this.active.r,
      first: this.firstVisibleRow,
      visible: this.visibleRows,
      total: this.filteredRows,
      column: col?.name,
      value: v === undefined ? undefined : v === null ? null : numeric ? formatFull(v) : String(v),
    });
  }

  _showScrubLabel() {
    this._syncPager();
    this._emitPosition();
  }
}
