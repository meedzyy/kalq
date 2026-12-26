import { mountPlugins } from "./plugins.js";
// Kalq Studio main application controller.

import { apiDownload, apiFetch, formatCell, installErrorBoundary, isDarkTheme, isNumericType, slugifyChartName, toast } from "./api.js";

installErrorBoundary();
mountPlugins(document.getElementById("plugins-mount"));
import { VirtualGrid } from "./grid.js";
import { NotebookView } from "./notebook.js";
import { ChartBuilder } from "./charts.js";
import { DashboardView } from "./dashboard.js";
import { DashApp } from "./dash-app.js";
import { formatDisplayNumber, importDatesNote, importWarningsNote, stripInferredUnits } from "./format.js";
import { confirmDialog, triggerUndo, undoToast, warningBox } from "./ui.js";
import { CommandPalette, MOD } from "./palette.js";
import { renderOnboarding, showShortcuts } from "./help.js";
import { chartSuggestions, formulaSuggestions, guideFromText } from "./suggest.js";
import { FormulaEditor } from "./formula-editor.js";
import { fetchIntent, openFunctionBrowser, renderCandidates } from "./function-browser.js";
import { openTableWizard } from "./table-wizard.js";
import { fetchCalc, openCalcEditor, openCalcManager, removeCalcColumn } from "./calc-columns.js";
import { describeCriteria } from "./criteria.js";
import { ModelView, openContextMenu } from "./model.js";
import { CleanView } from "./clean.js";
import { openAnalysisModal } from "./analysis.js";
import { installDrawer } from "./nav-drawer.js";

const state = {
  project: null,
  tables: [],
  charts: [],
  activeTable: null,
  activeTab: "table",
  colMenuTarget: null,
  formulas: [],
  queries: [],
};

// Views
const grid = new VirtualGrid(document.getElementById("grid-mount"), {
  onAddCalc: () => openAddCalc(),
  onColumnMenu: (col, rect) => openColumnMenu(col, rect),
  onMetaChange: (meta) => updateSheetToolbar(meta),
  onCellActivate: (text, col, rowIdx) => {
    const input = document.getElementById("formula-input");
    input.value = text;
    input.title = `${col.name}, row ${rowIdx + 1}`;
    toast(`${col.name}, row ${rowIdx + 1}: shown in formula bar`);
  },
});

const notebook = new NotebookView(document.getElementById("notebook-cells"), {
  getActiveTable: () => state.activeTable,
});

// Set while the chart builder was opened from a dashboard (edit a tile's chart / add a new one).
let returnToDash = null;

const chartBuilder = new ChartBuilder({
  onChartSaved: async (name) => {
    await refreshCharts();
    if (returnToDash) {
      const r = returnToDash;
      endDashReturn();
      switchTab("dashboard", { skipActivate: true });
      dashApp.afterBuilder(name, r.isNew);
    }
  },
});

function endDashReturn() {
  returnToDash = null;
  document.getElementById("dash-return-bar")?.remove();
}

function beginDashReturn(isNew) {
  endDashReturn();
  returnToDash = { isNew };
  const bar = document.createElement("div");
  bar.id = "dash-return-bar";
  bar.className = "dash-return-bar";
  const msg = document.createElement("span");
  msg.textContent = isNew ? "Building a chart for your dashboard. Save it to add it as a tile." : "Editing a dashboard chart. Save to return to the dashboard.";
  const back = document.createElement("button");
  back.type = "button";
  back.className = "btn btn-secondary btn-sm";
  back.id = "dash-return-btn";
  back.textContent = "\u2190 Back to dashboard";
  back.addEventListener("click", () => {
    endDashReturn();
    switchTab("dashboard", { skipActivate: true });
    dashApp.afterBuilder(null, false);
  });
  bar.append(msg, back);
  document.getElementById("panel-charts").prepend(bar);
  switchTab("charts");
}

const setLegacy = (on) => {
  document.getElementById("dash-legacy-toolbar").hidden = !on;
  document.getElementById("dashboard-grid").hidden = !on;
  document.getElementById("dash2").hidden = on;
  if (on) dashboard.refresh();
};

const dashApp = new DashApp({
  root: document.getElementById("dash2"),
  listEl: document.getElementById("dash-list"),
  newBtn: document.getElementById("dash-new-btn"),
  hooks: {
    legacy: setLegacy,
    show: (fn) => {
      switchTab("dashboard", { skipActivate: true });
      return fn();
    },
    editChart: async (name) => {
      beginDashReturn(false);
      await chartBuilder.loadSaved(name);
    },
    newChart: () => beginDashReturn(true),
  },
});
document.getElementById("dash-customize-btn").addEventListener("click", () => dashApp.convertLegacy());
dashApp.refreshList();

const dashboard = new DashboardView(document.getElementById("dashboard-grid"), {
  onEditChart: async (name) => {
    switchTab("charts");
    await chartBuilder.loadSaved(name);
  },
  onDeleteChart: (name) => deleteChart(name),
  onEmptyAction: () => switchTab("charts"),
});

// Notebook cell removal is undoable: snapshot the cell and its position before it goes.
const originalRemoveCell = notebook.removeCell.bind(notebook);
notebook.removeCell = (id) => {
  const index = notebook.cells.findIndex((c) => c.id === id);
  const snapshot = index >= 0 ? { ...notebook.cells[index], result: null, error: null } : null;
  originalRemoveCell(id);
  if (!snapshot) return;
  undoToast(`Removed ${snapshot.kind.toUpperCase()} cell`, () => {
    notebook.cells.splice(Math.min(index, notebook.cells.length), 0, snapshot);
    notebook.persist();
    notebook.render();
  });
};

// ---------------------------------------------------------------- Tabs & Navigation

const modelView = new ModelView(document.getElementById("panel-model"), {
  onOpenTable: (name) => {
    switchTab("table");
    selectTable(name);
  },
});

function switchTab(tab, { skipActivate = false } = {}) {
  state.activeTab = tab;
  document.querySelectorAll(".tab-btn").forEach((btn) => {
    const active = btn.dataset.tab === tab;
    btn.classList.toggle("active", active);
    btn.setAttribute("aria-selected", active ? "true" : "false");
    // on a phone the tab row scrolls sideways: keep the chosen tab in view
    if (active) btn.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  });
  document.querySelectorAll(".tab-panel").forEach((panel) => {
    const active = panel.id === `panel-${tab}`;
    panel.hidden = !active;
    panel.classList.toggle("active", active);
  });
  if (tab === "charts") {
    requestAnimationFrame(() => chartBuilder.resize());
  } else if (tab === "dashboard" && !skipActivate) {
    dashApp.activate();
  }
  if (tab === "dashboard") requestAnimationFrame(() => dashApp.resize());
  if (tab === "model") modelView.activate();
  if (tab === "clean" && !skipActivate) cleanActivate();
}

// ---------------------------------------------------------------- Clean mode

const clean = new CleanView(document.getElementById("panel-clean"), {
  onSaved: async () => {
    await refreshAll(state.activeTable);
  },
});

function cleanedQuery(name) {
  return state.queries.find((q) => q.name === name);
}

/** Open Clean on a table; a cleaned table reopens its saved steps. */
function openClean(name) {
  if (!name) {
    toast("Select a table to clean first");
    return;
  }
  switchTab("clean", { skipActivate: true });
  if (cleanedQuery(name)) clean.openQuery(name);
  else clean.openSource(name);
}

function cleanActivate() {
  const t = state.activeTable;
  if (!clean.source || (t && t !== clean.source && t !== clean.queryName)) openClean(t);
}
document.getElementById("clean-open-btn")?.addEventListener("click", () => openClean(state.activeTable));
document.getElementById("analyze-open-btn")?.addEventListener("click", () =>
  openAnalysisModal({ table: state.activeTable || "", columns: grid.columns || [] })
);
document.getElementById("formula-explain-btn")?.addEventListener("click", async () => {
  const formula = formulaInput.value.trim();
  const outEl = document.getElementById("formula-explain-out");
  if (!formula || !outEl) return;
  if (!outEl.hidden && outEl.dataset.formula === formula) {
    outEl.hidden = true;
    return;
  }
  try {
    const res = await apiFetch("/api/formula/explain", {
      method: "POST",
      body: JSON.stringify({ table: state.activeTable || "", formula }),
    });
    outEl.dataset.formula = formula;
    outEl.textContent = "";
    const p = document.createElement("div");
    p.textContent = res.plain_english || "(no explanation)";
    outEl.appendChild(p);
    if (Array.isArray(res.nodes) && res.nodes.length) {
      const chips = document.createElement("div");
      chips.className = "muted";
      chips.style.marginTop = "6px";
      chips.textContent = res.nodes.map((n) => `${n.text} [${n.grain} ${n.type}]`).join(" · ");
      outEl.appendChild(chips);
    }
    outEl.hidden = false;
  } catch (err) {
    toast(err.message, "error");
  }
});

document.querySelectorAll(".tab-btn").forEach((btn) => {
  btn.addEventListener("click", () => switchTab(btn.dataset.tab));
});

document.getElementById("sidebar-dashboard-btn").addEventListener("click", () => {
  switchTab("dashboard");
});

// ---------------------------------------------------------------- Theme Toggle (follows modern-web-guidance)

function applyThemeOverride(next) {
  const meta = document.querySelector('meta[name="color-scheme"]');
  if (next === "light" || next === "dark") {
    meta.content = next;
    try {
      localStorage.setItem("kalq-color-scheme", next);
    } catch (_) {}
  } else {
    meta.content = "light dark";
    try {
      localStorage.removeItem("kalq-color-scheme");
    } catch (_) {}
  }
  chartBuilder.rerenderTheme();
  dashboard.rerenderTheme();
  dashApp.rerenderTheme();
  notebook.rerenderCharts();
}

document.getElementById("theme-toggle").addEventListener("click", () => {
  const renderedDark = isDarkTheme();
  const target = renderedDark ? "light" : "dark";
  const sysDark = window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches;
  const sysScheme = sysDark ? "dark" : "light";
  applyThemeOverride(target === sysScheme ? null : target);
});

// ---------------------------------------------------------------- Sidebar: Tables, Charts, Drag-drop Import

async function refreshAll(selectTableName = null) {
  try {
    const [proj, allTables, charts, formulas, queries] = await Promise.all([
      apiFetch("/api/project"),
      apiFetch("/api/tables"),
      apiFetch("/api/charts"),
      apiFetch("/api/saved-formulas").catch(() => []),
      apiFetch("/api/queries/summary").catch(() => []),
    ]);
    state.queries = queries;
    state.formulas = formulas;
    // `<table>__calc` views are an implementation detail: the base table already shows its
    // calculated columns.
    // (derived tables made in the wizard are also flagged `calculated`, but have no __calc suffix)
    const tables = allTables.filter((t) => !/__calc$/i.test(t.name));
    // Cleaned tables are saved views: list them (with a "cleaned" badge) next to the real tables.
    for (const q of queries) {
      const hit = tables.find((t) => t.name === q.name);
      if (hit) hit.cleaned = true;
      else tables.push({ name: q.name, columns: q.columns, format: "view", source: q.source, cleaned: true });
    }
    state.project = proj;
    showOpenWarnings(proj.warnings);
    state.tables = tables;
    state.charts = charts;

    document.getElementById("project-name").textContent = proj.name || "Project";
    document.getElementById("topbar-project").textContent = proj.name || "Kalq Studio";
    document.title = `${proj.name || "Kalq"} \u2014 Kalq Studio`;
    document.getElementById("project-status").textContent = proj.read_only
      ? "Local · Read-only"
      : "Local · DuckDB";

    renderTableList();
    renderChartList();

    const target =
      selectTableName ||
      (state.activeTable && tables.some((t) => t.name === state.activeTable)
        ? state.activeTable
        : tables[0]?.name || null);

    await chartBuilder.setTables(tables, target);

    const panel = document.getElementById("panel-table");
    if (target) {
      panel.classList.remove("no-table");
      await selectTable(target);
    } else {
      state.activeTable = null;
      panel.classList.add("no-table");
      renderOnboarding(document.getElementById("grid-mount"), {
        onSample: () => loadSampleData(),
        onImport: () => fileInput.click(),
        onTab: (tab) => switchTab(tab),
      });
      document.getElementById("active-table-title").textContent = "No tables yet";
      document.getElementById("active-table-meta").textContent = "";
      renderFormulaSuggestions();
    }

    if (!notebook.cells.length) {
      notebook.init(proj.dir, target);
    }
  } catch (err) {
    toast(err.message, "error");
  }
}

async function refreshCharts() {
  try {
    state.charts = await apiFetch("/api/charts");
    renderChartList();
  } catch (err) {
    toast(err.message, "error");
  }
}

function renderTableList() {
  const ul = document.getElementById("table-list");
  document.getElementById("table-count").textContent = String(state.tables.length);
  ul.innerHTML = "";
  if (!state.tables.length) {
    const hint = document.createElement("li");
    hint.className = "nav-empty";
    hint.textContent = "No tables yet. Import a file to begin.";
    ul.appendChild(hint);
  }
  for (const t of state.tables) {
    const li = document.createElement("li");
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = `nav-item${state.activeTable === t.name ? " active" : ""}`;
    btn.setAttribute("role", "option");
    btn.setAttribute("aria-selected", state.activeTable === t.name ? "true" : "false");

    const icon = document.createElement("span");
    icon.className = "nav-icon";
    icon.textContent = t.calculated ? "fx" : "⊞";

    const name = document.createElement("span");
    name.className = "nav-name";
    name.textContent = t.name;

    btn.append(icon, name);
    if (t.calculated) {
      const tag = document.createElement("span");
      tag.className = "calc-tag";
      tag.textContent = "calc";
      btn.appendChild(tag);
    } else if (t.cleaned) {
      const tag = document.createElement("span");
      tag.className = "cleaned-tag";
      tag.textContent = "cleaned";
      tag.title = `Cleaned from ${t.source || "its source"}. Right-click to edit the steps.`;
      btn.appendChild(tag);
    } else {
      const meta = document.createElement("span");
      meta.className = "nav-meta";
      meta.textContent = `${t.columns}c`;
      btn.appendChild(meta);
    }

    btn.addEventListener("click", () => {
      switchTab("table");
      selectTable(t.name);
    });
    btn.addEventListener("contextmenu", (ev) => {
      ev.preventDefault();
      openContextMenu(ev.clientX, ev.clientY, [
        { label: "Open table", run: () => (switchTab("table"), selectTable(t.name)) },
        { label: t.cleaned ? "Edit cleaning steps" : "Clean data", id: "ctx-clean", run: () => openClean(t.name) },
        { label: "Show in model", id: "ctx-show-in-model", run: () => (switchTab("model"), modelView.showTable(t.name)) },
      ]);
    });
    li.appendChild(btn);
    ul.appendChild(li);
  }
}

function renderChartList() {
  const ul = document.getElementById("chart-list");
  document.getElementById("chart-count").textContent = String(state.charts.length);
  ul.innerHTML = "";
  for (const c of state.charts) {
    const li = document.createElement("li");
    li.className = "nav-row";
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "nav-item";
    btn.innerHTML = `<span class="nav-icon" aria-hidden="true">◔</span><span class="nav-name"></span>`;
    btn.querySelector(".nav-name").textContent = c.name;
    btn.addEventListener("click", async () => {
      switchTab("charts");
      await chartBuilder.loadSaved(c.name);
    });
    const del = document.createElement("button");
    del.type = "button";
    del.className = "nav-delete";
    del.textContent = "\u00d7";
    del.setAttribute("aria-label", `Delete chart ${c.name}`);
    del.title = `Delete chart ${c.name}`;
    del.addEventListener("click", (ev) => {
      ev.stopPropagation();
      deleteChart(c.name);
    });
    li.append(btn, del);
    ul.appendChild(li);
  }
  if (!state.charts.length) {
    const hint = document.createElement("li");
    hint.className = "nav-empty";
    hint.textContent = "Charts you save appear here.";
    ul.appendChild(hint);
  }
}

async function selectTable(name) {
  state.activeTable = name;
  renderTableList();
  // fetched alongside the rows so the fx headers cost no extra round trip
  const calcNames = fetchCalc(name).then((l) => l.map((c) => c.name), () => []);
  await Promise.all([grid.loadTable(name, true), calcNames]);
  const names = await calcNames;
  if (names.length !== grid.calcCols.size || names.some((n) => !grid.isCalc(n))) grid.setCalcColumns(names);
  await refreshFormats();
}

// ---------------------------------------------------------------- Column display formats

state.formatInfo = { formats: {}, suggested: {} };

/** Load saved + suggested display formats for the active table and apply them to the grid. */
async function refreshFormats() {
  if (!state.activeTable) return;
  try {
    const info = await apiFetch(`/api/tables/${encodeURIComponent(state.activeTable)}/formats`);
    state.formatInfo = info;
    grid.setFormats({ ...stripInferredUnits(info.suggested), ...info.formats });
  } catch (_) {
    state.formatInfo = { formats: {}, suggested: {} };
  }
}

async function saveColumnFormat(colName, format) {
  const info = await apiFetch(`/api/tables/${encodeURIComponent(state.activeTable)}/formats`, {
    method: "POST",
    body: JSON.stringify({ column: colName, format }),
  });
  state.formatInfo = info;
  grid.setFormats({ ...stripInferredUnits(info.suggested), ...info.formats });
}

function updateSheetToolbar(meta) {
  document.getElementById("active-table-title").textContent = meta.table;
  const totalStr = meta.totalRows.toLocaleString();
  const filtStr =
    meta.filteredRows !== meta.totalRows
      ? `${meta.filteredRows.toLocaleString()} of ${totalStr} rows`
      : `${totalStr} rows`;
  document.getElementById("active-table-meta").textContent = `${filtStr} · ${meta.columns.length} columns`;
  renderFormulaSuggestions();

  const start = meta.filteredRows === 0 ? 0 : meta.offset + 1;
  const end = Math.min(meta.offset + meta.rowCount, meta.filteredRows);
  document.getElementById("page-indicator").textContent = `${start.toLocaleString()}–${end.toLocaleString()} of ${meta.filteredRows.toLocaleString()}`;
  document.getElementById("page-prev").disabled = meta.offset <= 0;
  document.getElementById("page-next").disabled = meta.offset + meta.pageSize >= meta.filteredRows;

  const chips = document.getElementById("active-filters");
  chips.innerHTML = "";
  for (const f of meta.filters) {
    const chip = document.createElement("span");
    chip.className = "filter-chip";
    chip.textContent = f.op === "criteria" ? `${f.column} ${describeCriteria(f.value)}` : `${f.column} ${f.op}${f.value ? " " + f.value : ""}`;
    if (f.op === "criteria") chip.title = `Criteria: ${f.value}`;
    const rm = document.createElement("button");
    rm.type = "button";
    rm.textContent = "×";
    rm.setAttribute("aria-label", `Clear filter on ${f.column}`);
    rm.title = `Clear filter on ${f.column}`;
    rm.addEventListener("click", () => grid.clearFilter(f.column));
    chip.appendChild(rm);
    chips.appendChild(chip);
  }
}

document.getElementById("page-prev").addEventListener("click", () => grid.prevPage());
document.getElementById("page-next").addEventListener("click", () => grid.nextPage());

// Drag-and-drop import
const dropZone = document.getElementById("drop-zone");
const fileInput = document.getElementById("file-input");

async function uploadFiles(files) {
  const list = Array.from(files || []).filter(Boolean);
  if (!list.length) return;
  let last = null;
  let ok = 0;
  let progressToast = null;
  for (const file of list) {
    const fd = new FormData();
    fd.append("file", file);
    // Text-date order for this import (saved with the table); "auto" is the day-first default.
    const dateOrder = document.getElementById("import-date-order")?.value;
    if (dateOrder && dateOrder !== "auto") fd.append("date_order", dateOrder);
    try {
      progressToast?.remove();
      progressToast = toast(`Importing ${file.name}\u2026`);
      const res = await apiFetch("/api/import", { method: "POST", body: fd });
      progressToast?.remove();
      progressToast = null;
      if (list.length === 1) {
        const note = importDatesNote(res);
        toast(`Imported "${res.table}" (${res.row_count.toLocaleString()} rows)${note ? "; " + note : ""}`, "success");
      }
      const warned = importWarningsNote(res);
      if (warned) toast(`${file.name}: ${warned}`, "error");
      last = res.table;
      ok += 1;
    } catch (err) {
      progressToast?.remove();
      progressToast = null;
      toast(`${file.name}: ${err.message}`, "error");
    }
  }
  if (last) {
    await refreshAll(last);
    switchTab("table");
    showChartSuggestions();
    if (list.length > 1) toast(`Imported ${ok} of ${list.length} files`, ok === list.length ? "success" : "error");
  }
}

dropZone.addEventListener("click", () => fileInput.click());
dropZone.addEventListener("keydown", (ev) => {
  if (ev.key === "Enter" || ev.key === " ") {
    ev.preventDefault();
    fileInput.click();
  }
});
fileInput.addEventListener("change", () => {
  if (fileInput.files?.length) uploadFiles(fileInput.files);
  fileInput.value = "";
});
dropZone.addEventListener("dragover", (ev) => {
  ev.preventDefault();
  dropZone.classList.add("drag-over");
});
dropZone.addEventListener("dragleave", () => dropZone.classList.remove("drag-over"));
dropZone.addEventListener("drop", (ev) => {
  ev.preventDefault();
  dropZone.classList.remove("drag-over");
  if (ev.dataTransfer.files?.length) uploadFiles(ev.dataTransfer.files);
});

// ---------------------------------------------------------------- Formula Bar

const formulaInput = document.getElementById("formula-input");
const formulaSaveName = document.getElementById("formula-save-name");
const formulaResultBar = document.getElementById("formula-result-bar");
const formulaGrainBadge = document.getElementById("formula-grain-badge");
const formulaValueOut = document.getElementById("formula-value-out");
const formulaSqlToggle = document.getElementById("formula-sql-toggle");
const formulaSqlOut = document.getElementById("formula-sql-out");
const formulaPreviewRows = document.getElementById("formula-preview-rows");
const formulaEditor = new FormulaEditor(formulaInput, {
  getTable: () => state.activeTable,
  statusEl: document.getElementById("formula-status"),
});
const formulaIntent = document.getElementById("formula-intent");

/** Put a formula in the bar (replacing its text), validate it and focus the bar. */
function insertFormula(formula) {
  switchTab("table");
  formulaIntent.hidden = true;
  formulaEditor.setValue(formula);
  formulaInput.focus();
}

function openFunctions(tab = "browse") {
  return openFunctionBrowser({
    getTable: () => state.activeTable,
    getColumns: () => grid.columns,
    onInsert: insertFormula,
    tab,
  });
}

/** Plain English in the bar: show 1-3 candidate formulas with previews; false when none matched. */
async function showIntent(text) {
  let list = [];
  try {
    list = await fetchIntent(state.activeTable, text);
  } catch (_) {
    return false;
  }
  if (!list.length) return false;
  formulaResultBar.hidden = true;
  formulaIntent.hidden = false;
  renderCandidates(formulaIntent, list, (f) => {
    formulaIntent.hidden = true;
    formulaEditor.setValue(f);
    runFormula(false);
  });
  return true;
}

/** Plain English in the formula bar: explain the syntax and offer the matching formula as one click. */
function showFormulaGuide(expr, guide) {
  formulaResultBar.hidden = false;
  formulaSqlOut.hidden = true;
  formulaSqlToggle.hidden = true;
  formulaPreviewRows.hidden = true;
  formulaPreviewRows.innerHTML = "";
  formulaGrainBadge.className = "pill";
  formulaGrainBadge.textContent = "Guide";
  formulaValueOut.textContent = `${guide.message} `;
  if (guide.formula) {
    const use = document.createElement("button");
    use.type = "button";
    use.className = "btn btn-sm btn-secondary formula-guide-use";
    use.textContent = guide.formula;
    use.title = "Put this formula in the bar and run it";
    use.addEventListener("click", () => {
      formulaInput.value = guide.formula;
      formulaInput.focus();
      runFormula(false);
    });
    formulaValueOut.append(use, "?");
  }
}

let formulaWarn = null;

async function runFormula(save = false) {
  const expr = formulaInput.value.trim();
  if (!expr) return;
  const saveName = save ? formulaSaveName.value.trim() || "calc_col" : undefined;

  formulaIntent.hidden = true;
  if (!expr.startsWith("=") && /^[\p{L}]/u.test(expr) && (await showIntent(expr))) return;
  const guide = guideFromText(expr, state.activeTable, grid.columns);
  if (guide) {
    showFormulaGuide(expr, guide);
    return;
  }

  try {
    const res = await apiFetch("/api/eval", {
      method: "POST",
      body: JSON.stringify({
        formula: expr,
        table: state.activeTable || undefined,
        show_sql: true,
        save: saveName,
        limit: 12,
      }),
    });

    formulaResultBar.hidden = false;
    formulaSqlOut.hidden = true;
    formulaPreviewRows.hidden = true;
    formulaPreviewRows.innerHTML = "";
    formulaWarn?.remove();
    formulaWarn = warningBox(res.warnings);
    if (formulaWarn) formulaPreviewRows.before(formulaWarn);

    if (res.error) {
      formulaGrainBadge.className = "pill error";
      formulaGrainBadge.textContent = "Error";
      formulaValueOut.textContent = res.error;
    } else if (res.grain === "scalar") {
      formulaGrainBadge.className = "pill";
      formulaGrainBadge.textContent = "Scalar";
      formulaValueOut.textContent =
        typeof res.value === "number" ? formatDisplayNumber(res.value) : formatCell(res.value, false);
    } else {
      formulaGrainBadge.className = "pill";
      formulaGrainBadge.textContent = res.saved ? `Saved \u2192 ${res.view || res.saved}` : "Row preview";
      const vals = (res.rows || []).map((r) =>
        typeof r[0] === "number" ? formatDisplayNumber(r[0]) : formatCell(r[0], false)
      );
      formulaValueOut.textContent = `${vals.length} preview values${res.truncated ? "…" : ""}`;
      formulaPreviewRows.hidden = false;
      vals.forEach((v, i) => {
        const chip = document.createElement("span");
        chip.className = "preview-chip";
        chip.textContent = `#${i + 1}: ${v}`;
        formulaPreviewRows.appendChild(chip);
      });
    }

    if (res.sql) {
      formulaSqlToggle.hidden = false;
      formulaSqlOut.textContent = res.sql;
    } else {
      formulaSqlToggle.hidden = true;
    }

    if (res.saved) {
      toast(`Saved formula "${res.saved}"`, "success");
      await refreshAll(state.activeTable);
    }
  } catch (err) {
    formulaWarn?.remove();
    formulaResultBar.hidden = false;
    formulaGrainBadge.className = "pill error";
    formulaGrainBadge.textContent = "Error";
    formulaValueOut.textContent = err.message;
    formulaSqlToggle.hidden = true;
    formulaPreviewRows.hidden = true;
  }
}

document.getElementById("formula-run-btn").addEventListener("click", () => runFormula(false));
document.getElementById("formula-save-btn").addEventListener("click", () => runFormula(true));
formulaInput.addEventListener("keydown", (ev) => {
  if (ev.key === "Enter") {
    ev.preventDefault();
    runFormula(false);
  }
});
formulaSqlToggle.addEventListener("click", () => {
  formulaSqlOut.hidden = !formulaSqlOut.hidden;
});
document.getElementById("formula-close-btn").addEventListener("click", () => {
  formulaResultBar.hidden = true;
});

// ---------------------------------------------------------------- Suggestions (formulas, charts)

function renderFormulaSuggestions() {
  const box = document.getElementById("formula-suggest");
  if (!box) return;
  const items = state.activeTable ? formulaSuggestions(state.activeTable, grid.columns, grid.rows) : [];
  box.innerHTML = "";
  if (!items.length) {
    box.hidden = true;
    formulaInput.placeholder = "Type a formula, for example =SUM(Table[column])";
    return;
  }
  formulaInput.placeholder = `Try ${items[0].formula}`;
  const label = document.createElement("span");
  label.className = "suggest-label";
  label.textContent = "Try";
  box.appendChild(label);
  for (const it of items) {
    const chip = document.createElement("button");
    chip.type = "button";
    chip.className = "suggest-chip";
    chip.title = it.formula;
    chip.dataset.formula = it.formula;
    const mark = document.createElement("span");
    mark.className = "chip-mark";
    mark.textContent = "fx";
    const text = document.createElement("span");
    text.textContent = it.label;
    chip.append(mark, text);
    chip.addEventListener("click", () => {
      formulaInput.value = it.formula;
      formulaInput.focus();
      runFormula(false);
    });
    box.appendChild(chip);
  }
  box.hidden = false;
}

function uniqueChartName(base) {
  const taken = new Set(state.charts.map((c) => c.name.toLowerCase()));
  let name = base;
  let n = 2;
  while (taken.has(name.toLowerCase())) name = `${base}_${n++}`;
  return name;
}

/** After an import, offer 2-3 one-click charts based on the table's column types. */
function showChartSuggestions() {
  const box = document.getElementById("chart-suggest");
  if (!box) return;
  const table = state.activeTable;
  const ideas = table ? chartSuggestions(table, grid.columns, grid.rows) : [];
  box.innerHTML = "";
  if (!ideas.length) {
    box.hidden = true;
    return;
  }
  const label = document.createElement("span");
  label.className = "suggest-label";
  label.textContent = "Suggested charts";
  box.appendChild(label);
  for (const idea of ideas) {
    const chip = document.createElement("button");
    chip.type = "button";
    chip.className = "suggest-chip";
    chip.dataset.mark = idea.mark;
    const mark = document.createElement("span");
    mark.className = "chip-mark";
    mark.textContent = idea.mark;
    const text = document.createElement("span");
    text.textContent = idea.label;
    chip.append(mark, text);
    chip.addEventListener("click", async () => {
      const name = uniqueChartName(slugifyChartName(idea.title).toLowerCase().replace(/-/g, "_").slice(0, 60));
      try {
        await apiFetch("/api/chart", {
          method: "POST",
          body: JSON.stringify({ table, spec: idea.spec, save: name }),
        });
        box.hidden = true;
        await refreshCharts();
        switchTab("charts");
        await chartBuilder.loadSaved(name, { autoTitle: true });
        undoToast(`Saved chart "${idea.title}"`, async () => {
          await apiFetch(`/api/charts/${encodeURIComponent(name)}`, { method: "DELETE" });
          await refreshCharts();
          if (state.activeTab === "dashboard") dashboard.refresh();
        });
      } catch (err) {
        toast(err.message, "error");
      }
    });
    box.appendChild(chip);
  }
  const dismiss = document.createElement("button");
  dismiss.type = "button";
  dismiss.className = "btn btn-ghost btn-sm suggest-dismiss";
  dismiss.textContent = "Dismiss";
  dismiss.addEventListener("click", () => (box.hidden = true));
  box.appendChild(dismiss);
  box.hidden = false;
}

// ---------------------------------------------------------------- Undoable deletes

async function deleteChart(name) {
  const ok = await confirmDialog({
    title: `Delete chart "${name}"?`,
    message: "It is removed from Saved charts and the Dashboard. You can still undo right after.",
    confirmLabel: "Delete chart",
  });
  if (!ok) return;
  try {
    const res = await apiFetch(`/api/charts/${encodeURIComponent(name)}`, { method: "DELETE" });
    await refreshCharts();
    if (state.activeTab === "dashboard") dashboard.refresh();
    undoToast(`Deleted chart "${name}"`, async () => {
      await apiFetch(`/api/charts/${encodeURIComponent(name)}`, {
        method: "PUT",
        body: JSON.stringify({ yaml: res.yaml }),
      });
      await refreshCharts();
      if (state.activeTab === "dashboard") dashboard.refresh();
      toast(`Restored chart "${name}"`, "success");
    });
  } catch (err) {
    toast(err.message, "error");
  }
}

function calcFormulaFor(colName) {
  return state.formulas.find(
    (f) => f.name.toLowerCase() === colName.toLowerCase() && (!f.table || f.table === state.activeTable)
  );
}

function openAddCalc(column = null) {
  if (!state.activeTable) return toast("Open a table first", "error");
  const f = column ? calcFormulaFor(column) : null;
  openCalcEditor({
    table: state.activeTable,
    column,
    formula: f?.expr || "",
    onSaved: () => refreshAll(state.activeTable),
  });
}

async function deleteCalcColumn(colName) {
  if (state.activeTable) {
    await removeCalcColumn({ table: state.activeTable, name: colName, onChange: () => refreshAll(state.activeTable) });
    return;
  }
  const f = calcFormulaFor(colName);
  if (!f) return;
  try {
    await apiFetch(`/api/formulas/${encodeURIComponent(f.name)}`, { method: "DELETE" });
    await refreshAll(state.activeTable);
    undoToast(`Removed calculated column "${f.name}"`, async () => {
      await apiFetch("/api/eval", {
        method: "POST",
        body: JSON.stringify({ formula: f.expr, table: f.table || state.activeTable, save: f.name, limit: 1 }),
      });
      await refreshAll(state.activeTable);
      toast(`Restored column "${f.name}"`, "success");
    });
  } catch (err) {
    toast(err.message, "error");
  }
}

// ---------------------------------------------------------------- Sample data

async function loadSampleData() {
  try {
    toast("Loading sample data\u2026");
    const res = await apiFetch("/api/sample", { method: "POST" });
    await refreshAll(res.table);
    switchTab("table");
    if (!res.already_loaded) {
      toast(`Loaded "${res.table}" (${res.row_count.toLocaleString()} rows)`, "success");
      showChartSuggestions();
    }
  } catch (err) {
    toast(err.message, "error");
  }
}

// ---------------------------------------------------------------- Column Header Menu & Stats

const colMenu = document.getElementById("col-menu");
const colFilterOp = document.getElementById("col-filter-op");
const colFilterVal = document.getElementById("col-filter-val");
const statsDialog = document.getElementById("stats-dialog");

function openColumnMenu(col, rect) {
  state.colMenuTarget = col;
  document.getElementById("col-menu-name").textContent = `${col.name} (${col.type})`;
  const existing = grid.filters.find((f) => f.column === col.name);
  colFilterOp.value = existing?.op || "criteria";
  colFilterVal.value = existing?.value || "";
  const numeric = isNumericType(col.type);
  document.getElementById("col-fmt-section").hidden = !numeric;
  document.getElementById("col-remove-calc").hidden = !grid.isCalc(col.name);
  document.getElementById("col-edit-calc").hidden = !grid.isCalc(col.name);
  if (numeric) {
    const f = state.formatInfo.formats[col.name] || state.formatInfo.suggested[col.name];
    document.getElementById("col-fmt-kind").value = f?.kind || "default";
    document.getElementById("col-fmt-decimals").value = f?.decimals ?? "";
    document.getElementById("col-fmt-currency").value = f?.currency || "USD";
    document.getElementById("col-fmt-thousands").checked = f ? f.thousands !== false : true;
    document.getElementById("col-fmt-hint").textContent =
      !state.formatInfo.formats[col.name] && state.formatInfo.suggested[col.name]
        ? "Suggested from the column name. Apply to save it."
        : "Display only; the data is unchanged.";
  }

  colMenu.hidden = false;
  const left = Math.min(rect.left, window.innerWidth - 230);
  colMenu.style.maxHeight = `${window.innerHeight - 16}px`;
  colMenu.style.overflowY = "auto";
  const top = Math.min(rect.bottom + 4, window.innerHeight - colMenu.offsetHeight - 8);
  colMenu.style.left = `${Math.max(8, left)}px`;
  colMenu.style.top = `${Math.max(8, top)}px`;
}

function closeColumnMenu() {
  colMenu.hidden = true;
  state.colMenuTarget = null;
}

colMenu.addEventListener("click", (ev) => ev.stopPropagation());
document.addEventListener("click", () => {
  closeColumnMenu();
  exportMenu.hidden = true;
  exportMenuBtn.setAttribute("aria-expanded", "false");
});

colMenu.querySelectorAll("[data-col-action]").forEach((btn) => {
  btn.addEventListener("click", async () => {
    const col = state.colMenuTarget;
    if (!col) return;
    const act = btn.dataset.colAction;
    closeColumnMenu();
    if (act === "sort-asc") await grid.setSort(col.name, "asc");
    else if (act === "sort-desc") await grid.setSort(col.name, "desc");
    else if (act === "sort-clear") await grid.setSort(null, "asc");
    else if (act === "deep-profile")
      openAnalysisModal({
        table: state.activeTable || "",
        columns: grid.columns || [],
        initialOp: "column_profile_deep",
        initialColumn: col.name,
      });
    else if (act === "stats") await openColumnStats(col);
    else if (act === "remove-calc") await deleteCalcColumn(col.name);
    else if (act === "add-calc") openAddCalc();
    else if (act === "edit-calc") openAddCalc(col.name);
    else if (act === "manage-calc") openCalcManager({ table: state.activeTable, onChange: () => refreshAll(state.activeTable) });
  });
});

document.getElementById("col-fmt-apply").addEventListener("click", async () => {
  const col = state.colMenuTarget;
  if (!col) return;
  const kind = document.getElementById("col-fmt-kind").value;
  const dec = document.getElementById("col-fmt-decimals").value;
  closeColumnMenu();
  try {
    if (kind === "default") {
      await saveColumnFormat(col.name, null);
    } else {
      const format = {
        kind,
        thousands: document.getElementById("col-fmt-thousands").checked,
      };
      if (dec !== "") format.decimals = Math.max(0, Math.min(10, parseInt(dec, 10) || 0));
      if (kind === "currency") format.currency = document.getElementById("col-fmt-currency").value.trim().toUpperCase() || "USD";
      await saveColumnFormat(col.name, format);
    }
    toast(`Display format updated for ${col.name}`, "success");
  } catch (err) {
    toast(err.message, "error");
  }
});

document.getElementById("col-filter-apply").addEventListener("click", async () => {
  const col = state.colMenuTarget;
  if (!col) return;
  const op = colFilterOp.value;
  const val = colFilterVal.value;
  closeColumnMenu();
  if (op === "criteria" && !val.trim()) await grid.clearFilter(col.name);
  else await grid.setFilter(col.name, op, val);
});

colFilterVal.addEventListener("keydown", (ev) => {
  if (ev.key === "Enter") {
    ev.preventDefault();
    document.getElementById("col-filter-apply").click();
  }
});
colFilterOp.addEventListener("change", () => {
  document.getElementById("col-filter-hint").hidden = colFilterOp.value !== "criteria";
});

document.getElementById("col-filter-clear").addEventListener("click", async () => {
  const col = state.colMenuTarget;
  if (!col) return;
  closeColumnMenu();
  await grid.clearFilter(col.name);
});

async function openColumnStats(col) {
  document.getElementById("stats-dialog-title").textContent = `Statistics: ${col.name}`;
  const body = document.getElementById("stats-dialog-body");
  body.textContent = "Computing…";
  statsDialog.showModal();
  try {
    const s = await apiFetch("/api/analyze", {
      method: "POST",
      body: JSON.stringify({ kind: "describe", table: state.activeTable, column: col.name }),
    });
    const pairs = [
      ["Count", s.count],
      ["Mean", s.mean],
      ["Std deviation", s.std],
      ["Min", s.min],
      ["Q25", s.q25],
      ["Median", s.median],
      ["Q75", s.q75],
      ["Max", s.max],
    ];
    const gridEl = document.createElement("div");
    gridEl.className = "stats-grid";
    for (const [label, val] of pairs) {
      if (val === undefined) continue;
      const item = document.createElement("div");
      item.className = "stat-item";
      item.innerHTML = `<div class="stat-label"></div><div class="stat-val"></div>`;
      item.children[0].textContent = label;
      item.children[1].textContent = typeof val === "number" ? formatDisplayNumber(val) : formatCell(val, true);
      gridEl.appendChild(item);
    }
    body.innerHTML = "";
    body.appendChild(gridEl);
  } catch (err) {
    body.textContent = `Numeric statistics unavailable for this column: ${err.message}`;
  }
}

document.getElementById("stats-close-btn").addEventListener("click", () => statsDialog.close());

// ---------------------------------------------------------------- Notebook & Dashboard Toolbar Buttons

document.getElementById("nb-add-sql").addEventListener("click", () => notebook.addCell("sql"));
document.getElementById("nb-add-formula").addEventListener("click", () => notebook.addCell("formula"));
document.getElementById("nb-add-python").addEventListener("click", () => notebook.addCell("python"));
document.getElementById("nb-add-js").addEventListener("click", () => notebook.addCell("js"));
document.getElementById("nb-run-all").addEventListener("click", () => notebook.runAll());

document.getElementById("dash-refresh-btn").addEventListener("click", () => dashboard.refresh());
document.getElementById("dash-export-html-btn").addEventListener("click", () => dashboard.exportHtml());
document.getElementById("dash-export-bundle-btn").addEventListener("click", () => dashboard.exportBundle());

// ---------------------------------------------------------------- Export Menu

const exportMenuBtn = document.getElementById("export-menu-btn");
const exportMenu = document.getElementById("export-menu");

exportMenuBtn.addEventListener("click", (ev) => {
  ev.stopPropagation();
  const next = exportMenu.hidden;
  exportMenu.hidden = !next;
  exportMenuBtn.setAttribute("aria-expanded", next ? "true" : "false");
});

exportMenu.querySelectorAll("[data-export]").forEach((btn) => {
  btn.addEventListener("click", async () => {
    const fmt = btn.dataset.export;
    exportMenu.hidden = true;
    exportMenuBtn.setAttribute("aria-expanded", "false");
    if (fmt === "dashboard-html") {
      await dashboard.exportHtml();
    } else if (fmt === "bundle") {
      await dashboard.exportBundle();
    } else {
      if (!state.activeTable) {
        toast("Select a table to export", "error");
        return;
      }
      try {
        await apiDownload(
          "/api/export",
          {
            method: "POST",
            body: JSON.stringify({ table: state.activeTable, format: fmt }),
          },
          `${state.activeTable}.${fmt}`
        );
        toast(`Exported ${state.activeTable}.${fmt}`, "success");
      } catch (err) {
        toast(err.message, "error");
      }
    }
  });
});

// ---------------------------------------------------------------- Command palette, help, shortcuts

function isTyping(ev) {
  const t = ev.target;
  return !!t && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName));
}

function paletteActions() {
  const act = (id, label, group, run, extra = {}) => ({ id, label, group, run, ...extra });
  const out = [
    act("import", "Import data\u2026", "Data", () => fileInput.click(), { keywords: "file csv parquet open upload" }),
    act("sample", "Try sample data", "Data", () => loadSampleData(), { keywords: "demo example" }),
    act("fn-browser", "Function browser: search every function", "Formulas", () => openFunctions("browse"), { hint: `${MOD}⇧F`, keywords: "fx functions formula help insert" }),
    act("fn-describe", "Describe a formula in plain English", "Formulas", () => openFunctions("describe"), { keywords: "autocreate intent suggest ai natural language" }),
    act("fn-builder", "Formula builder: pick a function, fill the arguments", "Formulas", () => openFunctions("build"), { keywords: "guided wizard sumifs criteria" }),
    act("new-table", "New table\u2026", "Create", () => openNewTable(), { keywords: "wizard view create sql blank paste csv filter" }),
    act("add-calc", "Add calculated column\u2026", "Create", () => openAddCalc(), { keywords: "formula column field fx" }),
    act("manage-calc", "Manage calculated columns\u2026", "Create", () => state.activeTable && openCalcManager({ table: state.activeTable, onChange: () => refreshAll(state.activeTable) }), { keywords: "rename delete reorder fx" }),
    act("clean-table", "Clean data: open the Clean view for the current table", "Clean", () => openClean(state.activeTable), { keywords: "cleanse trim whitespace dedupe duplicates fix types dates power query applied steps" }),
    act("new-chart", "New chart", "Create", () => switchTab("charts"), { keywords: "chart builder graph plot" }),
    act("nb-sql", "New notebook cell: SQL", "Create", () => { switchTab("notebook"); notebook.addCell("sql"); }),
    act("nb-formula", "New notebook cell: formula", "Create", () => { switchTab("notebook"); notebook.addCell("formula"); }),
    act("nb-python", "New notebook cell: Python", "Create", () => { switchTab("notebook"); notebook.addCell("python"); }),
    act("nb-js", "New notebook cell: JS", "Create", () => { switchTab("notebook"); notebook.addCell("js"); }),
    act("tab-table", "Go to Table", "Navigate", () => switchTab("table"), { hint: "Alt+1" }),
    act("tab-notebook", "Go to Notebook", "Navigate", () => switchTab("notebook"), { hint: "Alt+2" }),
    act("tab-charts", "Go to Chart builder", "Navigate", () => switchTab("charts"), { hint: "Alt+3" }),
    act("tab-dashboard", "Go to Dashboard", "Navigate", () => switchTab("dashboard"), { hint: "Alt+4" }),
    act("tab-model", "Go to Model: tables and relationships", "Navigate", () => switchTab("model"), { hint: "Alt+5", keywords: "relationships diagram erd schema joins keys" }),
    act("model-suggest", "Suggest relationships between tables", "Model", () => { switchTab("model"); modelView.activate().then(() => modelView.toggleSuggestions(true)); }, { keywords: "join keys foreign detect" }),
    act("model-layout", "Auto-layout the data model", "Model", () => { switchTab("model"); modelView.activate().then(() => modelView.runAutoLayout()); }),
  ];
  for (const t of state.tables) {
    out.push(
      act(`table:${t.name}`, `Go to table: ${t.name}`, "Tables", () => {
        switchTab("table");
        selectTable(t.name);
      }, { keywords: "open show" })
    );
  }
  for (const q of state.queries) {
    out.push(act(`clean:${q.name}`, `Edit cleaning steps: ${q.name}`, "Clean", () => openClean(q.name), { keywords: "cleaned table query steps" }));
  }
  for (const c of state.charts) {
    out.push(
      act(`chart:${c.name}`, `Open chart: ${c.name}`, "Charts", async () => {
        switchTab("charts");
        await chartBuilder.loadSaved(c.name);
      })
    );
  }
  for (const [fmt, label] of [["csv", "CSV"], ["parquet", "Parquet"], ["xlsx", "Excel"], ["json", "JSON"]]) {
    out.push(
      act(`export:${fmt}`, `Export table as ${label}`, "Export", () =>
        exportMenu.querySelector(`[data-export="${fmt}"]`).click()
      )
    );
  }
  out.push(
    act("export-html", "Export dashboard as HTML", "Export", () => dashboard.exportHtml()),
    act("export-bundle", "Export reproducible bundle", "Export", () => dashboard.exportBundle()),
    act("theme", "Toggle light or dark theme", "View", () => document.getElementById("theme-toggle").click(), { keywords: "dark mode appearance" }),
    act("help", "Help: keyboard shortcuts", "Help", () => showShortcuts(), { hint: "?" })
  );
  return out;
}

const palette = new CommandPalette(paletteActions);
document.getElementById("palette-btn").addEventListener("click", () => palette.open());

function openNewTable() {
  return openTableWizard({
    getTables: () => state.tables,
    activeTable: state.activeTable,
    onCreated: async (name) => {
      await refreshAll(name);
      switchTab("table");
    },
  });
}
document.getElementById("new-table-btn").addEventListener("click", () => openNewTable());
document.getElementById("fx-btn").addEventListener("click", () => openFunctions("browse"));
document.getElementById("palette-mod").textContent = MOD;
document.getElementById("help-btn").addEventListener("click", () => showShortcuts());

document.addEventListener("keydown", (ev) => {
  if ((ev.metaKey || ev.ctrlKey) && ev.shiftKey && !ev.altKey && ev.key.toLowerCase() === "f") {
    ev.preventDefault();
    openFunctions("browse");
    return;
  }
  if ((ev.metaKey || ev.ctrlKey) && !ev.altKey && ev.key.toLowerCase() === "k") {
    ev.preventDefault();
    palette.toggle();
    return;
  }
  if ((ev.metaKey || ev.ctrlKey) && !ev.shiftKey && ev.key.toLowerCase() === "z" && !isTyping(ev)) {
    if (triggerUndo()) ev.preventDefault();
    return;
  }
  if (ev.key === "?" && !ev.metaKey && !ev.ctrlKey && !ev.altKey && !isTyping(ev)) {
    if (palette.isOpen) return;
    ev.preventDefault();
    showShortcuts();
    return;
  }
  if (ev.altKey && !ev.ctrlKey && !ev.metaKey) {
    if (ev.key === "1" || ev.code === "Digit1") { ev.preventDefault(); switchTab("table"); }
    if (ev.key === "2" || ev.code === "Digit2") { ev.preventDefault(); switchTab("notebook"); }
    if (ev.key === "3" || ev.code === "Digit3") { ev.preventDefault(); switchTab("charts"); }
    if (ev.key === "4" || ev.code === "Digit4") { ev.preventDefault(); switchTab("dashboard"); }
    if (ev.key === "5" || ev.code === "Digit5") { ev.preventDefault(); switchTab("model"); }
    if (ev.key === "6" || ev.code === "Digit6") { ev.preventDefault(); openClean(state.activeTable); }
  }
  if (ev.key === "Escape") {
    closeColumnMenu();
    exportMenu.hidden = true;
  }
});

// Phone and tablet: the sidebar is a drawer behind the topbar's menu button.
installDrawer(document, window);

// The desktop app linked a file: offer its table, and leave the grid, a chart being drafted and
// everything typed as they are.
async function offerNewTables() {
  try {
    const known = new Set(state.tables.map((t) => t.name));
    const fresh = (await apiFetch("/api/tables")).filter((t) => !known.has(t.name) && !/__calc$/i.test(t.name));
    if (!fresh.length) return;
    state.tables = [...state.tables, ...fresh];
    renderTableList();
    chartBuilder.tables = state.tables;
    const drafting = chartBuilder.source.kind === "sql" || chartBuilder.source.name;
    if (drafting) await chartBuilder.refreshViews();
    else await chartBuilder.setTables(state.tables, fresh[0].name);
    if (!state.activeTable) {
      document.getElementById("panel-table").classList.remove("no-table");
      await selectTable(fresh[0].name);
    }
    toast(`Added ${fresh.map((t) => t.name).join(", ")}`, "success");
  } catch (err) {
    toast(err.message, "error");
  }
}
window.addEventListener("kalq-tables-changed", offerNewTables);

/** What Kalq noticed while opening the project: stays until it is clicked away, shown once. */
function showOpenWarnings(warnings) {
  if (state.openWarningsShown || !warnings?.length) return;
  state.openWarningsShown = true;
  const el = document.createElement("div");
  el.className = "toast error";
  el.setAttribute("role", "alert");
  el.textContent = `${warnings.join(" \u00b7 ")} (click to close)`;
  el.addEventListener("click", () => el.remove());
  document.getElementById("toast-container")?.appendChild(el);
}

// Boot
refreshAll();

// Shared dashboard links (#dash=NAME&f=...) open straight into the dashboard tab.
if (new URLSearchParams(location.hash.slice(1)).get("dash")) switchTab("dashboard");
