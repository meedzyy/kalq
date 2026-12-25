// Notebook view: stack of SQL and Formula cells with Cmd/Ctrl+Enter execution,
// Table and Quick Chart output views, and per-project localStorage persistence.

import { warningBox } from "./ui.js";
import { apiFetch, formatCell, isDarkTheme, isNumericType, toast } from "./api.js";

const KINDS = ["sql", "formula", "python", "js"];
const LANG_OF = { python: "python", js: "js" };

function defaultCode(kind, tbl) {
  if (kind === "sql") return tbl ? `SELECT * FROM "${tbl}" LIMIT 20` : "SELECT 1 AS value";
  if (kind === "formula") return "=1 + 1";
  if (kind === "python") {
    return tbl
      ? `df = kalq.tables["${tbl}"]\nprint(len(df), "rows")\nkalq.output("summary", df.describe().reset_index())`
      : `print("hello from Python")\nkalq.result(6 * 7)`;
  }
  return tbl
    ? `const t = kalq.tables["${tbl}"];\nconsole.log(t.length, "rows");\nkalq.result(t.length);`
    : `console.log("hello from JavaScript");\nkalq.result(6 * 7);`;
}

/** kalq.chart(x) returns {__kalq_chart__: x}; the kernels pass it through as the cell value. */
function isWrappedChart(v) {
  return !!v && typeof v === "object" && !Array.isArray(v) && v.__kalq_chart__ && typeof v.__kalq_chart__ === "object";
}

/** A bare ECharts option (kalq.result(option)) or chart spec ({mark, encodings}) also renders as a chart. */
export function looksLikeChart(v) {
  if (!v || typeof v !== "object" || Array.isArray(v)) return false;
  if (Array.isArray(v.series) && v.series.length && v.series.every((s) => s && typeof s === "object")) return true;
  if (v.series && typeof v.series === "object" && v.series.type) return true;
  return typeof v.mark === "string" && !!v.encodings && typeof v.encodings === "object";
}

function isChartValue(v) {
  return isWrappedChart(v) || looksLikeChart(v);
}

function chartPayload(v) {
  return isWrappedChart(v) ? v.__kalq_chart__ : v;
}

function guessType(rows, i) {
  for (const r of rows) {
    if (r[i] !== null && r[i] !== undefined) return typeof r[i] === "number" ? "DOUBLE" : "VARCHAR";
  }
  return "VARCHAR";
}

export class NotebookView {
  constructor(mountEl, { getActiveTable }) {
    this.mount = mountEl;
    this.getActiveTable = getActiveTable;
    this.storageKey = "kalq-studio-nb-default";
    this.cells = [];
    this.chartInstances = new Map();
  }

  init(projectDir, defaultTable) {
    this.storageKey = `kalq-studio-nb:${projectDir || "default"}`;
    let saved = null;
    try {
      const raw = localStorage.getItem(this.storageKey);
      if (raw) saved = JSON.parse(raw);
    } catch (_) {}

    if (Array.isArray(saved) && saved.length > 0) {
      this.cells = saved.map((c) => ({
        id: c.id || crypto.randomUUID(),
        kind: KINDS.includes(c.kind) ? c.kind : "sql",
        code: c.code || "",
        view: "table",
        result: null,
        error: null,
      }));
    } else {
      const tbl = defaultTable || "Sales";
      this.cells = [
        {
          id: "cell-1",
          kind: "sql",
          code: `SELECT * FROM "${tbl}" LIMIT 25`,
          view: "table",
          result: null,
          error: null,
        },
        {
          id: "cell-2",
          kind: "formula",
          code: defaultTable ? `=COUNT(${tbl}[${""}])` : "=1 + 1",
          view: "table",
          result: null,
          error: null,
        },
      ];
      if (!defaultTable) {
        this.cells[0].code = "SELECT 1 AS ok, 42 AS answer";
      } else {
        this.cells[1].code = `=1 + 1`;
      }
    }
    this.render();
  }

  persist() {
    try {
      localStorage.setItem(
        this.storageKey,
        JSON.stringify(this.cells.map(({ id, kind, code }) => ({ id, kind, code })))
      );
    } catch (_) {}
  }

  addCell(kind = "sql", code = "") {
    const tbl = this.getActiveTable();
    const initial = code || defaultCode(kind, tbl);
    const cell = {
      id: `cell-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
      kind,
      code: initial,
      view: "table",
      result: null,
      error: null,
    };
    this.cells.push(cell);
    this.persist();
    this.render();
  }

  removeCell(id) {
    this._disposeChart(id);
    this.cells = this.cells.filter((c) => c.id !== id);
    this.persist();
    this.render();
  }

  moveCell(id, delta) {
    const idx = this.cells.findIndex((c) => c.id === id);
    const next = idx + delta;
    if (idx < 0 || next < 0 || next >= this.cells.length) return;
    const [item] = this.cells.splice(idx, 1);
    this.cells.splice(next, 0, item);
    this.persist();
    this.render();
  }

  async runCell(id, { quiet = false } = {}) {
    const cell = this.cells.find((c) => c.id === id);
    if (!cell) return;
    cell.error = null;
    // A formula cell holding a plain SELECT/WITH statement is SQL, whatever the selector says.
    if (cell.kind === "formula" && /^\s*(select|with)\b/i.test(cell.code)) cell.kind = "sql";
    cell.state = "running";
    this.render();
    try {
      if (cell.kind === "sql") {
        const res = await apiFetch("/api/query", {
          method: "POST",
          body: JSON.stringify({ sql: cell.code, limit: 500 }),
        });
        cell.result = {
          type: "table",
          columns: res.columns || [],
          rows: res.rows || [],
          truncated: !!res.truncated,
          warnings: res.warnings,
        };
      } else if (cell.kind === "python" || cell.kind === "js") {
        const tbl = this.getActiveTable();
        const res = await apiFetch("/api/run", {
          method: "POST",
          body: JSON.stringify({
            lang: LANG_OF[cell.kind],
            code: cell.code,
            inputs: tbl && cell.code.includes("kalq.tables") ? [tbl] : [],
          }),
        });
        cell.result = {
          type: "run",
          stdout: res.stdout || "",
          stderr: res.stderr || "",
          value: res.value,
          tables: (res.tables || []).map((t) => ({
            name: t.name,
            truncated: !!t.truncated,
            row_count: t.row_count,
            columns: t.columns.map((name, i) => ({ name, type: guessType(t.rows, i) })),
            rows: t.rows,
          })),
        };
      } else {
        const res = await apiFetch("/api/eval", {
          method: "POST",
          body: JSON.stringify({
            formula: cell.code,
            table: this.getActiveTable() || undefined,
            show_sql: true,
            limit: 100,
          }),
        });
        if (res.error) {
          cell.error = res.error;
          cell.result = null;
        } else if (res.grain === "scalar" && res.value !== undefined && res.value !== null) {
          cell.result = {
            type: "scalar",
            value: res.value,
            sql: res.sql,
            warnings: res.warnings,
          };
        } else {
          cell.result = {
            type: "table",
            columns: (res.columns || []).map((name) => ({ name, type: res.type || "VARCHAR" })),
            rows: res.rows || [],
            truncated: !!res.truncated,
            warnings: res.warnings,
          };
        }
      }
    } catch (err) {
      cell.error = err.message;
      cell.result = null;
    }
    cell.state = cell.error ? "error" : "done";
    this.render();
  }

  _setRunStatus(text, busy) {
    const st = document.getElementById("nb-run-status");
    if (st) st.textContent = text;
    const btn = document.getElementById("nb-run-all");
    if (btn) {
      btn.disabled = !!busy;
      btn.textContent = busy ? "Running…" : "Run All";
    }
  }

  async runAll() {
    if (this.running) return;
    this.running = true;
    const ids = this.cells.map((c) => c.id);
    for (const c of this.cells) c.state = "queued";
    this.render();
    let failed = 0;
    try {
      for (let i = 0; i < ids.length; i++) {
        this._setRunStatus(`Running cell ${i + 1} of ${ids.length}…`, true);
        await this.runCell(ids[i]);
        if (this.cells.find((c) => c.id === ids[i])?.state === "error") failed += 1;
      }
    } finally {
      this.running = false;
      const msg = failed
        ? `Finished: ${ids.length - failed} ok, ${failed} failed`
        : `Finished: ${ids.length} cell(s) ok`;
      this._setRunStatus(msg, false);
      toast(msg, failed ? "error" : "success");
    }
  }

  rerenderCharts() {
    for (const cell of this.cells) {
      if (cell.result?.type === "run" && isChartValue(cell.result.value)) {
        const box = this.mount.querySelector(`[data-custom-chart="${cell.id}"]`);
        if (box) this._mountCustomChart(cell, box, chartPayload(cell.result.value));
      }
      if (cell.view === "chart" && cell.result?.type === "table") {
        const box = this.mount.querySelector(`[data-chart-for="${cell.id}"]`);
        if (box) this._mountQuickChart(cell.id, box, cell.result);
      }
    }
  }

  _disposeChart(id) {
    const inst = this.chartInstances.get(id);
    if (inst) {
      inst.dispose();
      this.chartInstances.delete(id);
    }
  }

  render() {
    for (const id of Array.from(this.chartInstances.keys())) {
      this._disposeChart(id);
    }
    this.mount.innerHTML = "";

    if (this.cells.length === 0) {
      const empty = document.createElement("div");
      empty.className = "empty-state";
      empty.innerHTML = `<h3>Empty Notebook</h3><p>Add a SQL or Formula cell above to start an interactive analysis.</p>`;
      this.mount.appendChild(empty);
      return;
    }

    this.cells.forEach((cell, idx) => {
      try {
        this._renderCell(cell, idx);
      } catch (err) {
        console.error("notebook cell render failed", err);
        const card = document.createElement("article");
        card.className = "nb-cell";
        card.innerHTML = `<div class="pane-error" role="alert"></div>`;
        card.firstChild.textContent = `Cell ${idx + 1} could not be displayed (${err.message}). Edit or delete it to continue.`;
        this.mount.appendChild(card);
      }
    });
  }

  _renderCell(cell, idx) {
    {
      const card = document.createElement("article");
      card.className = "nb-cell";
      card.dataset.cellId = cell.id;
      if (cell.state) card.dataset.state = cell.state;

      const head = document.createElement("div");
      head.className = "nb-cell-head";

      const left = document.createElement("div");
      left.className = "nb-cell-head-left";

      const badge = document.createElement("span");
      badge.className = "badge";
      badge.textContent = `[${idx + 1}]`;

      const kindSel = document.createElement("select");
      kindSel.className = "select select-sm";
      kindSel.setAttribute("aria-label", "Cell language");
      kindSel.innerHTML = `<option value="sql">SQL</option><option value="formula">Formula</option><option value="python">Python</option><option value="js">JavaScript</option>`;
      kindSel.value = cell.kind;
      const onKind = () => {
        if (cell.kind === kindSel.value) return;
        cell.kind = kindSel.value;
        cell.result = null;
        cell.error = null;
        cell.state = undefined;
        this.persist();
        this.render();
      };
      kindSel.addEventListener("change", onKind);
      kindSel.addEventListener("input", onKind);

      left.append(badge, kindSel);
      if (cell.state) {
        const stBadge = document.createElement("span");
        stBadge.className = `badge nb-state nb-state-${cell.state}`;
        stBadge.setAttribute("role", "status");
        stBadge.textContent = { queued: "Queued", running: "Running…", done: "Done", error: "Failed" }[cell.state];
        left.append(stBadge);
      }

      const right = document.createElement("div");
      right.className = "nb-cell-head-right";

      const runBtn = document.createElement("button");
      runBtn.type = "button";
      runBtn.className = "btn btn-primary btn-sm";
      runBtn.textContent = "Run";
      runBtn.addEventListener("click", () => {
        cell.kind = kindSel.value;
        this.runCell(cell.id);
      });

      const upBtn = document.createElement("button");
      upBtn.type = "button";
      upBtn.className = "btn btn-ghost btn-sm";
      upBtn.textContent = "↑";
      upBtn.title = "Move cell up";
      upBtn.setAttribute("aria-label", "Move cell up");
      upBtn.disabled = idx === 0;
      upBtn.addEventListener("click", () => this.moveCell(cell.id, -1));

      const downBtn = document.createElement("button");
      downBtn.type = "button";
      downBtn.className = "btn btn-ghost btn-sm";
      downBtn.textContent = "↓";
      downBtn.title = "Move cell down";
      downBtn.setAttribute("aria-label", "Move cell down");
      downBtn.disabled = idx === this.cells.length - 1;
      downBtn.addEventListener("click", () => this.moveCell(cell.id, 1));

      const delBtn = document.createElement("button");
      delBtn.type = "button";
      delBtn.className = "btn btn-ghost btn-sm";
      delBtn.textContent = "✕";
      delBtn.title = "Delete cell";
      delBtn.setAttribute("aria-label", "Delete cell");
      delBtn.addEventListener("click", () => this.removeCell(cell.id));

      right.append(runBtn, upBtn, downBtn, delBtn);
      head.append(left, right);

      const editor = document.createElement("textarea");
      editor.className = "nb-editor";
      editor.value = cell.code;
      editor.spellcheck = false;
      editor.setAttribute("aria-label", `Cell ${idx + 1} code`);
      editor.addEventListener("input", () => {
        cell.code = editor.value;
        this.persist();
      });
      editor.addEventListener("keydown", (ev) => {
        if ((ev.metaKey || ev.ctrlKey) && ev.key === "Enter") {
          ev.preventDefault();
          this.runCell(cell.id);
        }
      });

      card.append(head, editor);

      if (cell.error || cell.result) {
        const out = document.createElement("div");
        out.className = "nb-output";

        if (cell.error) {
          const errEl = document.createElement("div");
          errEl.className = "pill error";
          errEl.textContent = cell.error;
          out.appendChild(errEl);
        } else if (cell.result.type === "run") {
          const r = cell.result;
          if (r.stdout) {
            const pre = document.createElement("pre");
            pre.className = "nb-stdout";
            pre.textContent = r.stdout;
            out.appendChild(pre);
          }
          if (isChartValue(r.value)) {
            const box = document.createElement("div");
            box.className = "nb-custom-chart";
            box.dataset.customChart = cell.id;
            box.setAttribute("role", "img");
            box.setAttribute("aria-label", "Chart produced by this cell");
            out.appendChild(box);
            requestAnimationFrame(() => this._mountCustomChart(cell, box, chartPayload(r.value)));
          } else if (r.value !== null && r.value !== undefined) {
            const bar = document.createElement("div");
            bar.className = "nb-output-bar";
            bar.innerHTML = `<span class="pill">Value</span>`;
            const val = document.createElement("div");
            val.className = "formula-value";
            val.textContent =
              typeof r.value === "object" ? JSON.stringify(r.value) : formatCell(r.value, typeof r.value === "number");
            out.append(bar, val);
          }
          for (const t of r.tables) {
            const bar = document.createElement("div");
            bar.className = "nb-output-bar";
            const info = document.createElement("span");
            info.textContent = `${t.name}: ${t.row_count} row(s)${t.truncated ? " (preview)" : ""}`;
            bar.appendChild(info);
            out.append(bar, this._renderMiniTable(t));
          }
          if (!r.stdout && (r.value === null || r.value === undefined) && r.tables.length === 0) {
            const none = document.createElement("div");
            none.className = "pill";
            none.textContent = "Done (no output)";
            out.appendChild(none);
          }
        } else if (cell.result.type === "scalar") {
          const bar = document.createElement("div");
          bar.className = "nb-output-bar";
          bar.innerHTML = `<span class="pill">Scalar</span>`;
          const val = document.createElement("div");
          val.className = "formula-value";
          val.textContent = formatCell(cell.result.value, typeof cell.result.value === "number");
          out.append(bar, val);
        } else {
          const bar = document.createElement("div");
          bar.className = "nb-output-bar";
          const info = document.createElement("span");
          info.textContent = `${cell.result.rows.length} row(s)${cell.result.truncated ? " (truncated)" : ""}`;

          const toggleWrap = document.createElement("div");
          toggleWrap.style.display = "flex";
          toggleWrap.style.gap = "4px";

          const tblBtn = document.createElement("button");
          tblBtn.type = "button";
          tblBtn.className = `btn btn-sm ${cell.view === "table" ? "btn-secondary" : "btn-ghost"}`;
          tblBtn.textContent = "Table";
          tblBtn.addEventListener("click", () => {
            cell.view = "table";
            this.render();
          });

          const chBtn = document.createElement("button");
          chBtn.type = "button";
          chBtn.className = `btn btn-sm ${cell.view === "chart" ? "btn-secondary" : "btn-ghost"}`;
          chBtn.textContent = "Quick Chart";
          chBtn.addEventListener("click", () => {
            cell.view = "chart";
            this.render();
          });

          toggleWrap.append(tblBtn, chBtn);
          bar.append(info, toggleWrap);
          if (cell.kind === "sql") bar.append(this._resultActions(cell, idx));
          out.appendChild(bar);
          if (cell.kind === "sql" && cell.saveViewOpen) out.appendChild(this._saveViewForm(cell, idx));

          if (cell.view === "chart") {
            const box = document.createElement("div");
            box.className = "nb-chart-box";
            box.dataset.chartFor = cell.id;
            out.appendChild(box);
            requestAnimationFrame(() => this._mountQuickChart(cell.id, box, cell.result));
          } else {
            out.appendChild(this._renderMiniTable(cell.result));
          }
        }
        const warn = warningBox(cell.result?.warnings);
        if (warn) out.prepend(warn);
        card.appendChild(out);
      }

      this.mount.appendChild(card);
    }
  }

  _resultActions(cell, idx) {
    const wrap = document.createElement("div");
    wrap.className = "nb-actions";
    const chart = document.createElement("button");
    chart.type = "button";
    chart.className = "btn btn-sm btn-ghost nb-chart-this";
    chart.textContent = "Chart this";
    chart.title = "Open this result in the chart builder";
    chart.addEventListener("click", () => {
      window.dispatchEvent(
        new CustomEvent("kalq:chart-sql", { detail: { sql: cell.code.trim().replace(/;+\s*$/, ""), label: `Cell ${idx + 1} result` } })
      );
    });
    const save = document.createElement("button");
    save.type = "button";
    save.className = "btn btn-sm btn-ghost nb-save-as-view";
    save.textContent = "Save as view";
    save.title = "Keep this query as a named source for charts";
    save.addEventListener("click", () => {
      cell.saveViewOpen = !cell.saveViewOpen;
      this.render();
    });
    wrap.append(chart, save);
    return wrap;
  }

  _saveViewForm(cell, idx) {
    const form = document.createElement("form");
    form.className = "nb-save-view";
    const input = document.createElement("input");
    input.className = "input input-sm";
    input.placeholder = "view_name";
    input.value = cell.viewName || `result_${idx + 1}`;
    input.setAttribute("aria-label", "View name");
    input.pattern = "[A-Za-z_][A-Za-z0-9_]*";
    input.title = "Letters, digits and _, not starting with a digit";
    const ok = document.createElement("button");
    ok.type = "submit";
    ok.className = "btn btn-sm btn-secondary";
    ok.textContent = "Save view";
    const msg = document.createElement("span");
    msg.className = "muted";
    msg.setAttribute("role", "status");
    form.append(input, ok, msg);
    form.addEventListener("submit", async (ev) => {
      ev.preventDefault();
      cell.viewName = input.value.trim();
      try {
        const v = await apiFetch("/api/views", {
          method: "POST",
          body: JSON.stringify({ name: cell.viewName, sql: cell.code.trim().replace(/;+\s*$/, "") }),
        });
        msg.textContent = `Saved view "${v.name}" (${v.row_count} rows). Pick it as a source in the chart builder.`;
        toast(`Saved view "${v.name}"`, "success");
        window.dispatchEvent(new CustomEvent("kalq:views-changed"));
      } catch (err) {
        msg.textContent = err.message;
      }
    });
    return form;
  }

  /** Render the payload of kalq.chart(): an ECharts option, or a chart spec bound to a source. */
  async _mountCustomChart(cell, box, payload) {
    if (!window.echarts) return;
    let option = payload;
    try {
      if (payload && payload.mark && !payload.series) {
        const src = payload.source || {};
        const body = { spec: payload };
        if (src.sql) body.sql = src.sql;
        else body.table = src.table || this.getActiveTable();
        if (!body.sql && !body.table) throw new Error("kalq.chart(spec) needs a source: {table} or {sql}");
        const res = await apiFetch("/api/chart", { method: "POST", body: JSON.stringify(body) });
        option = res.option;
        if (box.previousElementSibling?.classList.contains("calc-warn")) box.previousElementSibling.remove();
        const warn = warningBox(res.warnings);
        if (warn) box.before(warn);
      }
      this._disposeChart(cell.id);
      const inst = window.echarts.init(box, isDarkTheme() ? "dark" : null, { renderer: "canvas" });
      const opt = Object.assign({ backgroundColor: "transparent" }, option);
      inst.setOption(opt, true);
      this.chartInstances.set(cell.id, inst);
    } catch (err) {
      box.textContent = `Chart error: ${err.message}`;
      box.classList.add("pill", "error");
    }
  }

  _renderMiniTable(res) {
    const wrap = document.createElement("div");
    wrap.className = "nb-table-wrap";
    const tbl = document.createElement("table");
    tbl.className = "mini-table";
    const thead = document.createElement("thead");
    const hr = document.createElement("tr");
    for (const c of res.columns) {
      const th = document.createElement("th");
      th.textContent = c.name;
      hr.appendChild(th);
    }
    thead.appendChild(hr);
    const tbody = document.createElement("tbody");
    for (const row of res.rows.slice(0, 200)) {
      const tr = document.createElement("tr");
      row.forEach((v, i) => {
        const td = document.createElement("td");
        td.textContent = formatCell(v, isNumericType(res.columns[i]?.type));
        tr.appendChild(td);
      });
      tbody.appendChild(tr);
    }
    tbl.append(thead, tbody);
    wrap.appendChild(tbl);
    return wrap;
  }

  _mountQuickChart(id, box, res) {
    if (!window.echarts || !res.columns.length || !res.rows.length) return;
    this._disposeChart(id);
    const numIdx = res.columns.findIndex((c) => isNumericType(c.type));
    const xIdx = numIdx === 0 && res.columns.length > 1 ? 1 : 0;
    const yIdx = numIdx >= 0 ? numIdx : Math.min(1, res.columns.length - 1);

    const xData = res.rows.slice(0, 50).map((r) => String(r[xIdx] ?? ""));
    const yData = res.rows.slice(0, 50).map((r) => Number(r[yIdx]) || 0);

    const inst = window.echarts.init(box, isDarkTheme() ? "dark" : null, { renderer: "canvas" });
    inst.setOption({
      backgroundColor: "transparent",
      tooltip: { trigger: "axis" },
      grid: { left: 48, right: 20, top: 24, bottom: 36 },
      xAxis: { type: "category", data: xData },
      yAxis: { type: "value", name: res.columns[yIdx]?.name || "" },
      series: [{ type: "bar", data: yData, itemStyle: { borderRadius: [4, 4, 0, 0] } }],
    });
    this.chartInstances.set(id, inst);
  }
}
