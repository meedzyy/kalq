// New table wizard: source (existing table / SQL / blank / paste), filter (criteria builder or
// formula predicate), calculated fields with the autofill editor, live view vs materialised,
// a live preview of the first rows, then Create (POST /api/tables).

import { apiFetch, debounce, isNumericType, toast } from "./api.js";
import { CriteriaBuilder, predicateFormula } from "./criteria.js";
import { FormulaEditor } from "./formula-editor.js";
import { formatCell } from "./api.js";

const enc = encodeURIComponent;

function mk(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
}

const TYPES = ["text", "int", "number", "date", "datetime", "bool"];
const TYPE_LABEL = { text: "text", int: "whole number", number: "decimal number", date: "date", datetime: "date and time", bool: "yes/no" };

async function columnsOf(table) {
  const d = await apiFetch(`/api/tables/${enc(table)}/rows`, { method: "POST", body: JSON.stringify({ limit: 1 }) });
  return d.columns || [];
}

/** @param {{getTables: () => {name:string}[], activeTable?: string|null, onCreated: (table:string)=>void}} o */
export async function openTableWizard(o) {
  document.querySelector("dialog.tw-dialog")?.close();
  const tables = o.getTables();
  const s = {
    name: "",
    kind: tables.length ? "table" : "blank",
    srcTable: o.activeTable && tables.some((t) => t.name === o.activeTable) ? o.activeTable : tables[0]?.name || "",
    srcCols: [],
    picked: new Set(),
    filterMode: "criteria",
    filterFormula: "",
    sql: "SELECT * FROM ",
    blank: [{ name: "id", type: "int" }, { name: "name", type: "text" }],
    paste: "",
    calcs: [],
    materialize: false,
  };
  const dlg = mk("dialog", "modal-dialog tw-dialog");
  dlg.setAttribute("aria-label", "New table");
  dlg.innerHTML = `
    <div class="modal-header"><h2>New table</h2>
      <button type="button" class="btn btn-ghost btn-sm" data-act="close" aria-label="Close" title="Close">✕</button></div>
    <div class="modal-body tw-body">
      <label class="field-label" for="tw-name">Table name</label>
      <input id="tw-name" class="input" type="text" placeholder="e.g. NorthSales" autocomplete="off" spellcheck="false">
      <div class="tw-section">Source</div>
      <div class="tw-seg" role="tablist" aria-label="Source"></div>
      <div class="tw-source"></div>
      <div class="tw-section">Calculated fields <span class="muted">(optional)</span></div>
      <div class="tw-calcs"></div>
      <button type="button" class="btn btn-ghost btn-sm" id="tw-add-calc">+ Add calculated field</button>
      <div class="tw-section">Storage</div>
      <div class="tw-store">
        <label><input type="radio" name="tw-store" value="live" checked> <b>Live view</b> <span class="muted">always up to date, no copy</span></label>
        <label><input type="radio" name="tw-store" value="mat"> <b>Materialised</b> <span class="muted">saved as a Parquet file, fastest to query</span></label>
      </div>
      <div class="tw-section">Preview <span class="tw-rowcount muted"></span></div>
      <div class="tw-preview" aria-live="polite"></div>
    </div>
    <div class="modal-footer"><span class="tw-error" role="alert" hidden></span>
      <button type="button" class="btn btn-secondary" data-act="close">Cancel</button>
      <button type="button" class="btn btn-primary" id="tw-create">Create table</button></div>`;
  document.body.appendChild(dlg);
  const filterEditors = [];
  const calcEditors = [];
  const cleanup = (arr) => { while (arr.length) arr.pop().destroy(); };
  dlg.addEventListener("close", () => { cleanup(filterEditors); cleanup(calcEditors); dlg.remove(); });
  dlg.addEventListener("click", (ev) => {
    if (ev.target === dlg || ev.target.closest("[data-act=close]")) dlg.close();
  });
  const $ = (sel) => dlg.querySelector(sel);
  const nameIn = $("#tw-name");
  const errEl = $(".tw-error");
  const srcHost = $(".tw-source");
  const calcHost = $(".tw-calcs");
  const preview = $(".tw-preview");

  const srcTableForFormulas = () => (s.kind === "table" ? s.srcTable : null);

  // ---- body
  const buildBody = () => {
    const b = { name: s.name.trim(), calc: [], materialize: s.materialize };
    if (s.kind === "table") {
      b.from = { table: s.srcTable };
      if (s.picked.size && s.picked.size < s.srcCols.length) b.columns = s.srcCols.filter((c) => s.picked.has(c.name)).map((c) => c.name);
      if (s.filterMode === "criteria") {
        const f = predicateFormula(critRows(), s.srcCols);
        if (f) b.filter = f;
      } else if (s.filterFormula.trim()) b.filter = s.filterFormula.trim();
    } else if (s.kind === "sql") b.from = { sql: s.sql };
    else if (s.kind === "blank") b.from = { empty: s.blank.filter((c) => c.name.trim()).map((c) => ({ name: c.name.trim(), type: c.type })) };
    else b.from = { paste: s.paste };
    b.calc = s.calcs.filter((c) => c.name.trim() && c.formula.trim()).map((c) => ({ name: c.name.trim(), formula: c.formula.trim() }));
    return b;
  };
  let crit = null;
  const critRows = () => crit?.rows || [];

  const showError = (msg) => {
    errEl.hidden = !msg;
    errEl.textContent = msg || "";
  };

  const refreshPreview = debounce(async () => {
    const b = buildBody();
    const ready =
      (s.kind === "table" && s.srcTable) || (s.kind === "sql" && s.sql.trim().length > 10) || (s.kind === "blank" && b.from.empty.length) || (s.kind === "paste" && s.paste.trim());
    preview.textContent = "";
    $(".tw-rowcount").textContent = "";
    if (!ready) {
      preview.appendChild(mk("p", "fb-empty", "Choose a source to see the first rows."));
      return;
    }
    try {
      const r = await apiFetch("/api/tables/preview", { method: "POST", body: JSON.stringify(b) });
      showError("");
      if (r.row_count !== undefined && r.row_count !== null) $(".tw-rowcount").textContent = `· ${Number(r.row_count).toLocaleString()} rows, ${r.columns.length} columns`;
      const tbl = mk("table", "tw-table");
      const thead = mk("thead");
      const tr = mk("tr");
      r.columns.forEach((c) => {
        const th = mk("th", c.name && b.calc.some((x) => x.name === c.name) ? "tw-calc-col" : "", c.name);
        tr.appendChild(th);
      });
      thead.appendChild(tr);
      const tbody = mk("tbody");
      for (const row of r.rows) {
        const trr = mk("tr");
        row.forEach((v, i) => trr.appendChild(mk("td", isNumericType(r.columns[i].type) ? "num" : "", formatCell(v, isNumericType(r.columns[i].type)))));
        tbody.appendChild(trr);
      }
      if (!r.rows.length) tbody.appendChild(mk("tr", "", "")).appendChild(mk("td", "muted", "No rows match yet"));
      tbl.append(thead, tbody);
      preview.appendChild(tbl);
    } catch (e) {
      preview.appendChild(mk("p", "fb-empty err", e.message));
    }
  }, 450);

  // ---- source tabs
  const seg = $(".tw-seg");
  const KINDS = [["table", "From a table"], ["sql", "From SQL"], ["blank", "Blank"], ["paste", "Paste CSV"]];
  const drawSeg = () => {
    seg.textContent = "";
    for (const [k, label] of KINDS) {
      const b = mk("button", `tw-seg-btn${s.kind === k ? " active" : ""}`, label);
      b.type = "button";
      b.setAttribute("role", "tab");
      b.setAttribute("aria-selected", s.kind === k ? "true" : "false");
      b.dataset.kind = k;
      if (k === "table" && !tables.length) b.disabled = true;
      b.addEventListener("click", () => { s.kind = k; drawSeg(); drawSource(); drawCalcs(); refreshPreview(); });
      seg.appendChild(b);
    }
  };

  async function drawSource() {
    cleanup(filterEditors);
    srcHost.textContent = "";
    crit = null;
    if (s.kind === "table") {
      const row = mk("div", "tw-row");
      const sel = mk("select", "select");
      sel.id = "tw-src-table";
      sel.setAttribute("aria-label", "Source table");
      for (const t of tables) sel.appendChild(new Option(t.name, t.name));
      sel.value = s.srcTable;
      sel.addEventListener("change", async () => { s.srcTable = sel.value; await loadCols(); drawSource(); drawCalcs(); refreshPreview(); });
      row.append(mk("label", "field-label", "Table"), sel);
      srcHost.appendChild(row);
      if (!s.srcCols.length) await loadCols();
      const colsBox = mk("div", "tw-cols");
      colsBox.appendChild(mk("div", "field-label", "Columns to keep"));
      const grid = mk("div", "tw-colgrid");
      for (const c of s.srcCols) {
        const l = mk("label", "tw-col");
        const cb = mk("input");
        cb.type = "checkbox";
        cb.checked = s.picked.has(c.name);
        cb.addEventListener("change", () => { cb.checked ? s.picked.add(c.name) : s.picked.delete(c.name); refreshPreview(); });
        l.append(cb, mk("span", "", c.name), mk("span", "type-tag", isNumericType(c.type) ? "num" : /DATE|TIME/i.test(c.type) ? "date" : "text"));
        grid.appendChild(l);
      }
      colsBox.appendChild(grid);
      srcHost.appendChild(colsBox);
      const fbox = mk("div", "tw-filter");
      fbox.appendChild(mk("div", "field-label", "Keep only rows where…"));
      const fseg = mk("div", "tw-seg tw-seg-sm");
      for (const [k, label] of [["criteria", "Criteria builder"], ["formula", "Formula predicate"]]) {
        const b = mk("button", `tw-seg-btn${s.filterMode === k ? " active" : ""}`, label);
        b.type = "button";
        b.dataset.mode = k;
        b.addEventListener("click", () => { s.filterMode = k; drawSource(); refreshPreview(); });
        fseg.appendChild(b);
      }
      fbox.appendChild(fseg);
      if (s.filterMode === "criteria") {
        const host = mk("div", "tw-crit");
        fbox.appendChild(host);
        crit = new CriteriaBuilder(host, { columns: s.srcCols, onChange: refreshPreview, rows: s.critRows });
        s.critRows = crit.rows;
      } else {
        const inp = mk("input", "input tw-pred");
        inp.type = "text";
        inp.placeholder = "=[@Money Amount] > 100";
        inp.value = s.filterFormula;
        inp.setAttribute("aria-label", "Filter formula");
        const st = mk("div", "fe-status");
        st.hidden = true;
        fbox.append(inp, st);
        const ed = new FormulaEditor(inp, { getTable: srcTableForFormulas, statusEl: st, onChange: (v) => { s.filterFormula = v; refreshPreview(); } });
        filterEditors.push(ed);
      }
      srcHost.appendChild(fbox);
    } else if (s.kind === "sql") {
      const ta = mk("textarea", "input tw-sql");
      ta.rows = 5;
      ta.value = s.sql;
      ta.spellcheck = false;
      ta.setAttribute("aria-label", "SQL query");
      ta.placeholder = "SELECT region, sum(amount) AS total FROM sales GROUP BY region";
      ta.addEventListener("input", () => { s.sql = ta.value; refreshPreview(); });
      srcHost.append(mk("div", "field-label", "A SELECT query over your tables"), ta);
    } else if (s.kind === "blank") {
      const box = mk("div", "tw-blank");
      const draw = () => {
        box.textContent = "";
        s.blank.forEach((c, i) => {
          const r = mk("div", "tw-row");
          const n = mk("input", "input input-sm");
          n.type = "text";
          n.value = c.name;
          n.placeholder = "column name";
          n.setAttribute("aria-label", "Column name");
          n.addEventListener("input", () => { c.name = n.value; refreshPreview(); });
          const t = mk("select", "select select-sm");
          t.setAttribute("aria-label", "Column type");
          for (const ty of TYPES) t.appendChild(new Option(TYPE_LABEL[ty], ty));
          t.value = c.type;
          t.addEventListener("change", () => { c.type = t.value; refreshPreview(); });
          const rm = mk("button", "btn btn-ghost btn-sm", "×");
          rm.type = "button";
          rm.title = "Remove column";
          rm.setAttribute("aria-label", "Remove column");
          rm.addEventListener("click", () => { s.blank.splice(i, 1); draw(); refreshPreview(); });
          r.append(n, t, rm);
          box.appendChild(r);
        });
        const add = mk("button", "btn btn-ghost btn-sm", "+ Add column");
        add.type = "button";
        add.addEventListener("click", () => { s.blank.push({ name: "", type: "text" }); draw(); });
        box.appendChild(add);
      };
      draw();
      srcHost.append(mk("div", "field-label", "Define the columns"), box);
    } else {
      const ta = mk("textarea", "input tw-paste");
      ta.rows = 6;
      ta.value = s.paste;
      ta.spellcheck = false;
      ta.setAttribute("aria-label", "CSV text");
      ta.placeholder = "region,amount\nNorth,100\nSouth,50";
      ta.addEventListener("input", () => { s.paste = ta.value; refreshPreview(); });
      const clip = mk("button", "btn btn-secondary btn-sm", "Paste from clipboard");
      clip.type = "button";
      clip.addEventListener("click", async () => {
        try {
          ta.value = await navigator.clipboard.readText();
          s.paste = ta.value;
          refreshPreview();
        } catch (_) {
          toast("Clipboard access was blocked; paste into the box with Cmd/Ctrl+V.", "error");
        }
      });
      srcHost.append(mk("div", "field-label", "CSV with a header row (or tab-separated from a spreadsheet)"), ta, clip);
    }
  }

  async function loadCols() {
    try {
      s.srcCols = s.srcTable ? await columnsOf(s.srcTable) : [];
    } catch (_) {
      s.srcCols = [];
    }
    s.picked = new Set(s.srcCols.map((c) => c.name));
    s.critRows = undefined;
  }

  // ---- calculated fields
  function drawCalcs() {
    cleanup(calcEditors);
    calcHost.textContent = "";
    s.calcs.forEach((c, i) => {
      const row = mk("div", "tw-calc");
      const n = mk("input", "input input-sm tw-calc-name");
      n.type = "text";
      n.placeholder = "Field name";
      n.value = c.name;
      n.setAttribute("aria-label", "Calculated field name");
      n.addEventListener("input", () => { c.name = n.value; refreshPreview(); });
      const f = mk("input", "input tw-calc-formula");
      f.type = "text";
      f.placeholder = "=[@Money Amount] * 0.9";
      f.value = c.formula;
      f.setAttribute("aria-label", "Calculated field formula");
      const st = mk("div", "fe-status");
      st.hidden = true;
      const rm = mk("button", "btn btn-ghost btn-sm", "×");
      rm.type = "button";
      rm.title = "Remove field";
      rm.setAttribute("aria-label", "Remove calculated field");
      rm.addEventListener("click", () => { s.calcs.splice(i, 1); drawCalcs(); refreshPreview(); });
      const top = mk("div", "tw-calc-top");
      top.append(n, f, rm);
      row.append(top, st);
      calcHost.appendChild(row);
      const ed = new FormulaEditor(f, { getTable: srcTableForFormulas, statusEl: st, onChange: (v) => { c.formula = v; refreshPreview(); } });
      calcEditors.push(ed);
    });
  }

  $("#tw-add-calc").addEventListener("click", () => {
    s.calcs.push({ name: "", formula: "" });
    drawCalcs();
    calcHost.querySelector(".tw-calc:last-child .tw-calc-name")?.focus();
  });
  dlg.querySelectorAll("input[name=tw-store]").forEach((r) => r.addEventListener("change", () => { s.materialize = r.value === "mat" && r.checked; }));
  nameIn.addEventListener("input", () => { s.name = nameIn.value; showError(""); });

  $("#tw-create").addEventListener("click", async () => {
    const b = buildBody();
    if (!b.name) { nameIn.focus(); showError("Give the table a name."); return; }
    if (!/^[\p{L}\p{N}_]+$/u.test(b.name)) { nameIn.focus(); showError("Use letters, digits and underscores in the name."); return; }
    if (tables.some((t) => t.name.toLowerCase() === b.name.toLowerCase())) { nameIn.focus(); showError(`A table named "${b.name}" already exists.`); return; }
    const btn = $("#tw-create");
    btn.disabled = true;
    showError("");
    try {
      const r = await apiFetch("/api/tables", { method: "POST", body: JSON.stringify(b) });
      dlg.close();
      toast(`Created table "${r.table || b.name}"`, "success");
      await o.onCreated(r.table || b.name);
    } catch (e) {
      showError(e.message);
      btn.disabled = false;
    }
  });

  drawSeg();
  await drawSource();
  drawCalcs();
  dlg.showModal();
  nameIn.focus();
  refreshPreview();
  return dlg;
}
