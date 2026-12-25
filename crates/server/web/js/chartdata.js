// Accessible data for charts: derive a plain table (and a one-line description) from an
// ECharts option so screen readers get series names and values, not just a canvas.

const MAX_ROWS = 200;

function firstOption(option) {
  return option?.baseOption ? Object.assign({}, option.baseOption, option.options?.[0] || {}) : option || {};
}

function axisOf(opt, key) {
  const a = opt[key];
  return Array.isArray(a) ? a[0] : a;
}

function cellValue(d) {
  if (d === null || d === undefined) return "";
  if (typeof d === "object" && !Array.isArray(d)) return cellValue(d.value);
  if (Array.isArray(d)) return d.map(cellValue).join(", ");
  return d;
}

/** Returns { description, columns: string[], rows: any[][] }. */
export function describeOption(option) {
  const frames = option?.options?.length ? option.options : [option?.baseOption ? {} : option];
  const base = option?.baseOption || option || {};
  const frameLabels = base.timeline?.data || [];
  const rows = [];
  let columns = ["Series", "Category", "Value"];
  const seriesNames = new Set();
  let kinds = new Set();

  frames.forEach((frame, fi) => {
    const opt = frame && frame.series ? Object.assign({}, base, frame) : base;
    const series = (frame && frame.series) || opt.series || [];
    const xa = axisOf(opt, "xAxis");
    const ya = axisOf(opt, "yAxis");
    const cats = xa?.type === "category" ? xa.data : ya?.type === "category" ? ya.data : null;
    for (const s of series) {
      seriesNames.add(s.name || s.type);
      kinds.add(s.type);
      (s.data || []).forEach((d, i) => {
        if (rows.length >= MAX_ROWS) return;
        let cat = cats ? cats[i] : "";
        let val = cellValue(d);
        if (!cats) {
          if (d && typeof d === "object" && !Array.isArray(d) && d.name !== undefined) cat = d.name;
          else if (Array.isArray(d) && d.length > 1) {
            cat = cellValue(d[0]);
            val = d.slice(1).map(cellValue).join(", ");
          } else cat = String(i + 1);
        }
        const row = [s.name || s.type || "", cat, val];
        if (frameLabels.length) row.unshift(frameLabels[fi] ?? fi + 1);
        rows.push(row);
      });
    }
  });
  if (frameLabels.length) columns = ["Frame", ...columns];
  const names = [...seriesNames].filter(Boolean);
  const kind = [...kinds].filter(Boolean).join("/") || "chart";
  const title = firstOption(option).title;
  const t = Array.isArray(title) ? title[0]?.text : title?.text;
  const description =
    `${t ? t + ". " : ""}${kind} chart with ${names.length} series${names.length ? " (" + names.slice(0, 8).join(", ") + ")" : ""}` +
    `${frameLabels.length ? `, ${frameLabels.length} animation frames` : ""}. ` +
    `${rows.length} data point${rows.length === 1 ? "" : "s"}${rows.length >= MAX_ROWS ? " shown (truncated)" : ""} are listed in the chart data table.`;
  return { description, columns, rows };
}

/**
 * Fill `host` with a collapsible, accessible table and set aria-description on `canvasEl`.
 * `table` ({columns, rows, total}) is the plotted data from the server: one named column per
 * field, one row per record (animation frames included as the time field), which is what an
 * audit needs. Without it (custom notebook options) the table is derived from the option.
 */
export function attachChartData(host, canvasEl, option, label, table) {
  host.innerHTML = "";
  if (!option) {
    canvasEl.removeAttribute("aria-description");
    return;
  }
  const derived = describeOption(option);
  const useTable = table && Array.isArray(table.columns) && table.columns.length;
  const columns = useTable ? table.columns : derived.columns;
  const rows = useTable ? table.rows : derived.rows;
  const total = useTable ? table.total ?? rows.length : rows.length;
  const description = useTable
    ? `${derived.description.split(". ")[0]}. ${total} plotted row${total === 1 ? "" : "s"} with columns ${columns.join(", ")} are listed in the chart data table.`
    : derived.description;
  canvasEl.setAttribute("aria-description", description);
  const details = document.createElement("details");
  details.className = "chart-data";
  const sum = document.createElement("summary");
  sum.textContent = total > rows.length ? `Chart data (first ${rows.length} of ${total.toLocaleString()} rows)` : `Chart data (${rows.length} rows)`;
  const wrap = document.createElement("div");
  wrap.className = "nb-table-wrap";
  const tbl = document.createElement("table");
  tbl.className = "mini-table";
  const cap = document.createElement("caption");
  cap.className = "sr-only";
  cap.textContent = label || "Chart data";
  const thead = document.createElement("thead");
  const hr = document.createElement("tr");
  for (const c of columns) {
    const th = document.createElement("th");
    th.scope = "col";
    th.textContent = c;
    hr.appendChild(th);
  }
  thead.appendChild(hr);
  const tbody = document.createElement("tbody");
  for (const r of rows) {
    const tr = document.createElement("tr");
    for (const v of r) {
      const td = document.createElement("td");
      td.textContent = String(v);
      tr.appendChild(td);
    }
    tbody.appendChild(tr);
  }
  tbl.append(cap, thead, tbody);
  wrap.appendChild(tbl);
  details.append(sum, wrap);
  host.appendChild(details);
}
