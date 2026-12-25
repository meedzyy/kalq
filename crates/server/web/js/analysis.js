// Interactive Analysis Drawer (H4): SPSS-style dialog over /api/analysis/{op}
// that previews results with ECharts, displays provenance + copyable `kalq analyze` CLI syntax,
// and lets users cancel long-running DuckDB queries via POST /api/cancel.

import { apiFetch, isDarkTheme, isNumericType, toast } from "./api.js";

const OPS = [
  { id: "column_profile_deep", label: "Deep column profile", cli: "column-profile-deep", needsTable: true },
  { id: "trend", label: "Trend curve (R², p-values)", cli: "trend", needsTable: true },
  { id: "forecast", label: "Forecast (AutoETS / MSTL)", cli: "forecast", needsTable: true },
  { id: "anomalies", label: "Anomaly detection", cli: "anomalies", needsTable: true },
  { id: "decompose", label: "Decomposition tree", cli: "decompose", needsTable: true },
  { id: "key_drivers", label: "Key drivers", cli: "key-drivers", needsTable: true },
  { id: "goal_seek", label: "Goal seek (Brent)", cli: "goal-seek", needsTable: false },
  { id: "data_table_1d", label: "1-D What-if table", cli: "data-table-1d", needsTable: false },
  { id: "data_table_2d", label: "2-D What-if grid", cli: "data-table-2d", needsTable: false },
  { id: "tornado", label: "Tornado sensitivity", cli: "tornado", needsTable: false },
];

/** Build the equivalent copyable `kalq analyze <op> ...` CLI invocation. */
export function buildCliCommand(op, payload) {
  const def = OPS.find((o) => o.id === op);
  const sub = def ? def.cli : op.replace(/_/g, "-");
  const q = (v) => `'${String(v).replace(/'/g, "'\\''")}'`;
  const parts = ["kalq", "analyze", sub];
  for (const [k, v] of Object.entries(payload || {})) {
    if (v === undefined || v === null || v === "" || k === "op") continue;
    const flag = `--${k.replace(/_/g, "-")}`;
    if (Array.isArray(v)) {
      if (v.length === 0) continue;
      if (typeof v[0] === "object") parts.push(flag, q(JSON.stringify(v)));
      else parts.push(flag, q(v.join(",")));
    } else if (typeof v === "object") {
      if (Object.keys(v).length === 0) continue;
      parts.push(flag, q(JSON.stringify(v)));
    } else {
      parts.push(flag, q(v));
    }
  }
  return parts.join(" ");
}

function el(tag, cls, text) {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text !== undefined) node.textContent = text;
  return node;
}

function fmtStat(v) {
  if (v === null || v === undefined || v === "") return "—";
  const n = Number(v);
  if (!Number.isFinite(n)) return String(v);
  if (Math.abs(n) >= 1000) return n.toLocaleString(undefined, { maximumFractionDigits: 2 });
  if (Math.abs(n) >= 1) return n.toLocaleString(undefined, { maximumFractionDigits: 3 });
  return n.toLocaleString(undefined, { maximumFractionDigits: 4 });
}

function parseMaybeJson(v) {
  if (v && typeof v === "object") return v;
  if (typeof v === "string") {
    try {
      return JSON.parse(v);
    } catch (_) {
      return null;
    }
  }
  return null;
}

function renderPreviewChart(mount, res, op) {
  mount.textContent = "";
  const table = res?.result_table;
  const spec = res?.viz_spec;
  if (!table || !Array.isArray(table.rows) || !table.rows.length || !window.echarts) {
    mount.appendChild(el("p", "muted", "No chartable rows returned."));
    return null;
  }
  const cols = (table.columns || []).map((c) => c.name);
  const dark = isDarkTheme();
  const chart = window.echarts.init(mount, dark ? "dark" : undefined);

  // Deep column profile: plot the Freedman-Diaconis histogram instead of a 1-bar mean chart.
  if (op === "column_profile_deep") {
    const histIdx = cols.indexOf("histogram");
    const hist =
      parseMaybeJson(res?.metadata?.histogram) ||
      (histIdx >= 0 ? parseMaybeJson(table.rows[0]?.[histIdx]) : null);
    const edges = Array.isArray(hist?.edges) ? hist.edges : [];
    const counts = Array.isArray(hist?.counts) ? hist.counts : [];
    if (counts.length && edges.length >= counts.length + 1) {
      const labels = counts.map((_, i) => `${fmtStat(edges[i])}–${fmtStat(edges[i + 1])}`);
      chart.setOption({
        animation: false,
        backgroundColor: "transparent",
        tooltip: { trigger: "axis" },
        grid: { left: 52, right: 20, top: 34, bottom: 56, containLabel: true },
        xAxis: {
          type: "category",
          data: labels,
          axisLabel: { rotate: counts.length > 6 ? 25 : 0, fontSize: 11 },
        },
        yAxis: { type: "value", name: "Count" },
        series: [{ type: "bar", name: "Count", data: counts, itemStyle: { borderRadius: [3, 3, 0, 0] } }],
      });
      return chart;
    }
  }

  // Key drivers: ranked horizontal bar chart of effect sizes.
  if (op === "key_drivers") {
    const driverIdx = Math.max(0, cols.indexOf("driver"));
    const effIdx = cols.indexOf("effect_size") >= 0 ? cols.indexOf("effect_size") : 2;
    const rows = table.rows.slice(0, 12);
    chart.setOption({
      animation: false,
      backgroundColor: "transparent",
      tooltip: { trigger: "axis" },
      grid: { left: 16, right: 48, top: 16, bottom: 32, containLabel: true },
      xAxis: { type: "value", name: "Effect size", nameLocation: "middle", nameGap: 22 },
      yAxis: {
        type: "category",
        inverse: true,
        data: rows.map((r) => String(r[driverIdx] ?? "")),
      },
      series: [
        {
          type: "bar",
          name: "Effect size",
          data: rows.map((r) => Number(Number(r[effIdx] ?? 0).toFixed(4))),
          label: { show: true, position: "right" },
          itemStyle: { borderRadius: [0, 4, 4, 0] },
        },
      ],
    });
    return chart;
  }

  const xField = spec?.encodings?.x?.field || cols[0];
  const yField = spec?.encodings?.y?.field || cols[1] || cols[0];
  const xi = Math.max(0, cols.indexOf(xField));
  const yi = Math.max(0, cols.indexOf(yField));
  const mark = spec?.mark || "bar";
  const type = mark === "scatter" ? "scatter" : mark === "line" ? "line" : "bar";
  chart.setOption({
    animation: false,
    backgroundColor: "transparent",
    tooltip: { trigger: type === "scatter" ? "item" : "axis" },
    grid: { left: 56, right: 20, top: 20, bottom: 44, containLabel: true },
    xAxis: {
      type: type === "scatter" ? "value" : "category",
      name: xField,
      data: type === "scatter" ? undefined : table.rows.slice(0, 200).map((r) => r[xi]),
    },
    yAxis: { type: "value", name: yField },
    series: [
      {
        type,
        name: yField,
        data:
          type === "scatter"
            ? table.rows.slice(0, 500).map((r) => [r[xi], r[yi]])
            : table.rows.slice(0, 200).map((r) => r[yi]),
      },
    ],
  });
  return chart;
}

export async function openAnalysisModal({ table = "", columns = [], initialOp = "column_profile_deep", initialColumn = "" } = {}) {
  document.getElementById("analysis-modal-backdrop")?.remove();

  const backdrop = el("div", "modal-backdrop");
  backdrop.id = "analysis-modal-backdrop";
  const modal = el("div", "modal analysis-modal");
  modal.setAttribute("role", "dialog");
  modal.setAttribute("aria-label", "Interactive analysis");

  const header = el("div", "modal-header");
  header.appendChild(el("h2", "modal-title", table ? `Analyze ${table}` : "Interactive analysis"));
  const closeBtn = el("button", "btn btn-ghost btn-sm", "✕");
  closeBtn.type = "button";
  closeBtn.setAttribute("aria-label", "Close analysis dialog");
  let chartInst = null;
  const onKey = (ev) => {
    if (ev.key === "Escape") close();
  };
  const close = () => {
    document.removeEventListener("keydown", onKey);
    if (chartInst) chartInst.dispose();
    backdrop.remove();
  };
  document.addEventListener("keydown", onKey);
  closeBtn.addEventListener("click", close);
  header.appendChild(closeBtn);

  const body = el("div", "modal-body analysis-body");
  const controls = el("div", "analysis-controls");

  const opSel = el("select", "select");
  opSel.id = "analysis-op-select";
  for (const o of OPS) {
    const opt = el("option", "", o.label);
    opt.value = o.id;
    if (o.id === initialOp) opt.selected = true;
    opSel.appendChild(opt);
  }
  const opRow = el("label", "field-row");
  opRow.append(el("span", "field-label", "Analysis"), opSel);

  const fieldsBox = el("div", "analysis-fields");
  const btnRow = el("div", "analysis-actions");
  const runBtn = el("button", "btn btn-primary", "Run analysis");
  runBtn.type = "button";
  const cancelBtn = el("button", "btn btn-ghost", "Cancel query");
  cancelBtn.type = "button";
  cancelBtn.hidden = true;
  btnRow.append(runBtn, cancelBtn);

  controls.append(opRow, fieldsBox, btnRow);

  const output = el("div", "analysis-output");
  const cliBar = el("div", "analysis-cli-bar");
  const cliCode = el("code", "analysis-cli-code", "");
  const copyCliBtn = el("button", "btn btn-ghost btn-sm", "Copy CLI");
  copyCliBtn.type = "button";
  copyCliBtn.addEventListener("click", () => {
    navigator.clipboard?.writeText(cliCode.textContent || "");
    toast("Copied CLI command");
  });
  cliBar.append(cliCode, copyCliBtn);

  const chartMount = el("div", "analysis-chart");
  chartMount.style.height = "260px";
  const summaryBox = el("div", "analysis-summary");
  output.append(cliBar, chartMount, summaryBox);

  body.append(controls, output);
  modal.append(header, body);
  backdrop.appendChild(modal);
  backdrop.addEventListener("click", (e) => {
    if (e.target === backdrop) close();
  });
  document.body.appendChild(backdrop);

  const numCols = columns.filter((c) => isNumericType(c.type)).map((c) => c.name);
  const allCols = columns.map((c) => c.name);
  const catCols = columns.filter((c) => !isNumericType(c.type)).map((c) => c.name);

  let inputs = {};
  const addSelect = (key, label, opts, def = "", allowEmpty = false) => {
    const sel = el("select", "select");
    if (allowEmpty) {
      const e = el("option", "", "(none)");
      e.value = "";
      sel.appendChild(e);
    }
    for (const v of opts) {
      const o = el("option", "", v);
      o.value = v;
      if (v === def) o.selected = true;
      sel.appendChild(o);
    }
    const row = el("label", "field-row");
    row.append(el("span", "field-label", label), sel);
    fieldsBox.appendChild(row);
    inputs[key] = () => (sel.value === "" ? undefined : sel.value);
  };
  const addText = (key, label, def = "", parser = (v) => v) => {
    const inp = el("input", "input");
    inp.type = "text";
    inp.value = String(def);
    const row = el("label", "field-row");
    row.append(el("span", "field-label", label), inp);
    fieldsBox.appendChild(row);
    inputs[key] = () => {
      const raw = inp.value.trim();
      return raw === "" ? undefined : parser(raw);
    };
  };

  function buildFields() {
    fieldsBox.textContent = "";
    inputs = {};
    const op = opSel.value;
    const defNum = initialColumn && numCols.includes(initialColumn) ? initialColumn : numCols[0] || allCols[0] || "";
    const defNum2 = numCols[1] || defNum;
    const defCat = catCols[0] || allCols[0] || "";

    if (op === "column_profile_deep") {
      addSelect("column", "Column", numCols.length ? numCols : allCols, defNum);
    } else if (op === "trend") {
      addSelect("x", "X column", allCols, allCols[0] || "");
      addSelect("y", "Y column", numCols.length ? numCols : allCols, defNum2);
      addSelect("kind", "Curve", ["linear", "log", "exp", "poly2", "power"], "linear");
      addSelect("group", "Group by", catCols, "", true);
    } else if (op === "forecast") {
      addSelect("date", "Time / period", allCols, allCols[0] || "");
      addSelect("value", "Value", numCols.length ? numCols : allCols, defNum);
      addText("horizon", "Horizon", 5, Number);
      addSelect("group", "Group by", catCols, "", true);
      addText("season", "Season (optional)", "", Number);
    } else if (op === "anomalies") {
      addSelect("date", "Time / period", allCols, allCols[0] || "");
      addSelect("value", "Value", numCols.length ? numCols : allCols, defNum);
      addSelect("method", "Method", ["robust_z", "iqr", "stl_resid"], "robust_z");
      addSelect("group", "Group by", catCols, "", true);
    } else if (op === "decompose") {
      addSelect("measure", "Measure", numCols.length ? numCols : allCols, defNum);
      addSelect("agg", "Aggregate", ["sum", "avg", "count", "min", "max"], "sum");
      addText("dims", "Dimensions (comma)", catCols.slice(0, 3).join(","), (s) => s.split(",").map((x) => x.trim()).filter(Boolean));
    } else if (op === "key_drivers") {
      addSelect("target", "Target", numCols.length ? numCols : allCols, defNum);
      addText(
        "candidates",
        "Candidate columns",
        allCols.filter((c) => c !== defNum).slice(0, 8).join(","),
        (s) => s.split(",").map((x) => x.trim()).filter(Boolean)
      );
    } else if (op === "goal_seek") {
      addText("formula", "Formula", "x^2");
      addText("variable", "Variable", "x");
      addText("target", "Target", 25, Number);
      addText("lower", "Lower bound", 0, Number);
      addText("upper", "Upper bound", 10, Number);
    } else if (op === "data_table_1d") {
      addText("formula", "Formula", "x^2");
      addText("inputs", "Grid JSON", '[{"name":"x","start":1,"end":10,"steps":10}]', JSON.parse);
    } else if (op === "data_table_2d") {
      addText("formula", "Formula", "x*y");
      addText("inputs", "Grids JSON", '[{"name":"x","start":1,"end":5,"steps":5},{"name":"y","start":2,"end":6,"steps":5}]', JSON.parse);
    } else if (op === "tornado") {
      addText("formula", "Formula", "price * qty - cost");
      addText("baseline", "Baseline JSON", '{"price":20,"qty":100,"cost":500}', JSON.parse);
      addText("percent", "Swing ±%", 10, Number);
    }
    updateCliPreview();
  }

  function currentPayload() {
    const op = opSel.value;
    const def = OPS.find((o) => o.id === op);
    const body = {};
    if (def?.needsTable && table) body.table = table;
    for (const [k, getter] of Object.entries(inputs)) {
      const val = getter();
      if (val !== undefined) body[k] = val;
    }
    return body;
  }

  function updateCliPreview() {
    try {
      cliCode.textContent = buildCliCommand(opSel.value, currentPayload());
    } catch (_) {
      cliCode.textContent = "kalq analyze ... (fix JSON input)";
    }
  }

  opSel.addEventListener("change", buildFields);
  fieldsBox.addEventListener("input", updateCliPreview);

  cancelBtn.addEventListener("click", async () => {
    try {
      await apiFetch("/api/cancel", { method: "POST" });
      toast("Query cancellation requested");
    } catch (e) {
      toast(e.message, "error");
    }
  });

  async function run() {
    let payload;
    try {
      payload = currentPayload();
    } catch (e) {
      toast(`Invalid input: ${e.message}`, "error");
      return;
    }
    updateCliPreview();
    runBtn.disabled = true;
    cancelBtn.hidden = false;
    summaryBox.textContent = "Running…";
    try {
      const res = await apiFetch(`/api/analysis/${encodeURIComponent(opSel.value)}`, {
        method: "POST",
        body: JSON.stringify(payload),
      });
      if (chartInst) chartInst.dispose();
      chartInst = renderPreviewChart(chartMount, res, opSel.value);
      summaryBox.textContent = "";
      const tblName = res?.result_table?.name;
      const rowCount = res?.result_table?.rows?.length ?? 0;
      summaryBox.appendChild(
        el("p", "muted", `Session table "${tblName}" (${rowCount} rows) · method: ${res?.provenance?.method || opSel.value}`)
      );
      if (opSel.value === "column_profile_deep" && res?.result_table?.rows?.[0]) {
        const cols = (res.result_table.columns || []).map((c) => c.name);
        const r = res.result_table.rows[0];
        const get = (name) => {
          const i = cols.indexOf(name);
          return i >= 0 ? r[i] : undefined;
        };
        const qm = parseMaybeJson(res?.metadata?.quantiles_and_moments) || parseMaybeJson(get("quantiles_and_moments")) || {};
        const grid = el("div", "analysis-stats");
        const items = [
          ["Count", get("count") ?? res?.metadata?.count],
          ["Mean", get("mean") ?? res?.metadata?.mean],
          ["Median", qm.p50 ?? qm.median],
          ["Std dev", qm.std ?? qm.stddev],
          ["Min", qm.min],
          ["Max", qm.max],
          ["IQR outliers", get("iqr_outliers") ?? res?.metadata?.iqr_outliers],
          ["Normality p", get("normality_p") ?? res?.metadata?.normality_p],
        ];
        for (const [label, val] of items) {
          if (val === undefined || val === null) continue;
          const card = el("div", "stat-item");
          card.append(el("div", "stat-label", label), el("div", "stat-val", fmtStat(val)));
          grid.appendChild(card);
        }
        summaryBox.appendChild(grid);
      } else if (opSel.value === "key_drivers" && res?.result_table?.rows) {
        const ul = el("ul", "analysis-notes");
        for (const r of res.result_table.rows.slice(0, 5)) {
          ul.appendChild(el("li", "", String(r[5] || r[0])));
        }
        summaryBox.appendChild(ul);
      } else if (res?.metadata && Object.keys(res.metadata).length) {
        const pre = el("pre", "code-preview", JSON.stringify(res.metadata, null, 2).slice(0, 1400));
        summaryBox.appendChild(pre);
      }
    } catch (e) {
      summaryBox.textContent = "";
      summaryBox.appendChild(el("p", "error-text", e.message));
    } finally {
      runBtn.disabled = false;
      cancelBtn.hidden = true;
    }
  }

  runBtn.addEventListener("click", run);
  buildFields();
  if (initialColumn && table) run();
}
