// Clean mode: the transform catalog, step forms with live preview, and the Applied Steps list.

import { fmtNum, kindOf } from "./clean-profile.js";

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}

// ---------------------------------------------------------------- icons (24px stroke paths or glyph text)

const PATHS = {
  trim: "M4 7h16M7 12h10M10 17h4",
  change_type: "M4 7h10M4 12h6M4 17h10M17 8l3 3-3 3",
  replace: "M4 8h13l-3-3M20 16H7l3 3",
  fill: "M12 4v12M7 11l5 5 5-5M5 20h14",
  drop_nulls: "M12 3a9 9 0 100 18 9 9 0 000-18zM6 6l12 12",
  dedupe: "M9 9h11v11H9zM4 4h11v3M4 4v11h3",
  filter: "M3 5h18l-7 8v6l-4-2v-4z",
  split: "M12 4v16M6 9l-3 3 3 3M18 9l3 3-3 3",
  merge: "M4 6l8 6-8 6M20 6l-8 6 8 6",
  rename: "M4 20h4l11-11-4-4L4 16zM13 7l4 4",
  drop_columns: "M5 7h14M10 7V4h4v3M7 7l1 13h8l1-13",
  reorder: "M7 4v16M3 8l4-4 4 4M17 20V4M13 16l4 4 4-4",
  outliers: "M3 20h18M7 16v.01M11 14v.01M15 15v.01M12 5v.01M17 13v.01",
  unpivot: "M4 5h16v5H4zM12 14v6M8 17l4 3 4-3",
  pivot: "M4 5h5v14H4zM13 5h7v5h-7zM13 14h7v5h-7z",
  extract: "M4 6h16v14H4zM4 10h16M8 3v4M16 3v4",
};
const GLYPH = { case: "Aa", standardize: "≈", calc: "fx", sql: "SQL", source: "SRC" };

export function icon(op) {
  const span = el("span", "cl-ic");
  if (PATHS[op]) {
    span.innerHTML = `<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="${PATHS[op]}"/></svg>`;
  } else {
    span.textContent = GLYPH[op] || "?";
    span.classList.add("glyph");
  }
  return span;
}

// ---------------------------------------------------------------- catalog

const TYPES = [
  ["text", "Text"],
  ["integer", "Whole number"],
  ["number", "Decimal number"],
  ["date", "Date"],
  ["datetime", "Date and time"],
  ["boolean", "True / false"],
];

/** Field kinds: column, columns, text, number, select, check, mapping, list, textarea, multi. */
export const OPS = {
  trim: {
    label: "Trim whitespace",
    group: "Clean",
    help: "Remove leading, trailing and repeated spaces. Empty results become blanks.",
    fields: [
      { key: "columns", type: "columns", label: "Columns", only: "text", allowEmpty: true, help: "None selected = every text column" },
      { key: "collapse", type: "check", label: "Also collapse repeated inner spaces", default: true },
    ],
  },
  case: {
    label: "Change case",
    group: "Clean",
    fields: [
      { key: "columns", type: "columns", label: "Columns", only: "text", required: true },
      { key: "to", type: "select", label: "Convert to", options: [["upper", "UPPER CASE"], ["lower", "lower case"], ["title", "Title Case"]], default: "title" },
    ],
  },
  replace: {
    label: "Replace values",
    group: "Clean",
    fields: [
      { key: "column", type: "column", label: "Column", only: "text", required: true },
      { key: "find", type: "text", label: "Find", required: true },
      { key: "with", type: "text", label: "Replace with" },
      { key: "match", type: "select", label: "Match", options: [["whole", "Whole value"], ["contains", "Contains"], ["regex", "Regular expression"]], default: "whole" },
      { key: "case", type: "check", label: "Match case", default: false },
    ],
  },
  fill: {
    label: "Fill blanks",
    group: "Clean",
    fields: [
      { key: "columns", type: "columns", label: "Columns", required: true },
      { key: "strategy", type: "select", label: "Fill with", options: [["value", "A fixed value"], ["zero", "Zero"], ["mean", "Average (mean)"], ["median", "Median"], ["mode", "Most common value"], ["forward", "Value above (fill down)"], ["backward", "Value below (fill up)"]], default: "value" },
      { key: "value", type: "text", label: "Value", show: (v) => v.strategy === "value" },
    ],
  },
  drop_nulls: {
    label: "Remove blank rows",
    group: "Rows",
    help: "With columns chosen, removes rows where any of them is blank. With none chosen, removes only rows that are blank in every column.",
    fields: [{ key: "columns", type: "columns", label: "Columns", allowEmpty: true, help: "None selected = completely empty rows" }],
  },
  dedupe: {
    label: "Remove duplicates",
    group: "Rows",
    fields: [
      { key: "columns", type: "columns", label: "Duplicate means same value in", allowEmpty: true, help: "None selected = identical in every column" },
      { key: "keep", type: "select", label: "Keep", options: [["first", "First occurrence"], ["last", "Last occurrence"]], default: "first" },
    ],
  },
  filter: {
    label: "Filter rows",
    group: "Rows",
    fields: [
      { key: "_mode", type: "select", label: "Filter by", options: [["criteria", "Column and criteria"], ["formula", "Formula"]], default: "criteria", virtual: true },
      { key: "column", type: "column", label: "Column", required: true, show: (v) => v._mode === "criteria" },
      { key: "criteria", type: "text", label: "Keep rows where value is", placeholder: ">10   10..20   North|South   No*", required: true, show: (v) => v._mode === "criteria" },
      { key: "formula", type: "textarea", label: "Keep rows where", placeholder: "=[@Amount]>0", required: true, show: (v) => v._mode === "formula" },
    ],
    parse: (s) => ({ ...s, _mode: s.formula ? "formula" : "criteria" }),
  },
  change_type: {
    label: "Change type",
    group: "Type",
    fields: [
      { key: "column", type: "column", label: "Column", required: true },
      { key: "to", type: "select", label: "Change to", options: TYPES, default: "number" },
      { key: "format", type: "text", label: "Date format", placeholder: "%d/%m/%Y", show: (v) => v.to === "date" || v.to === "datetime", help: "strptime codes: %d day, %m month, %Y year, %H hour. Leave empty to auto-detect ISO dates." },
      { key: "decimal", type: "select", label: "Decimal sign", options: [["", "As the column shows"], [".", "Point: 1,234.50"], [",", "Comma: 1.234,50"]], default: "", show: (v) => v.to === "number" || v.to === "integer" },
      { key: "on_error", type: "select", label: "If a value does not convert", options: [["null", "Make it blank"], ["drop_row", "Remove the row"], ["keep_text", "Keep the text"]], default: "null" },
    ],
  },
  extract: {
    label: "Extract date parts",
    group: "Type",
    fields: [
      { key: "column", type: "column", label: "Date column", only: "date", required: true },
      { key: "parts", type: "multi", label: "Parts", options: [["year", "Year"], ["quarter", "Quarter"], ["month", "Month"], ["week", "Week"], ["day", "Day"], ["weekday", "Weekday name"], ["hour", "Hour"], ["minute", "Minute"]], default: ["year", "month"] },
    ],
  },
  split: {
    label: "Split column",
    group: "Columns",
    fields: [
      { key: "column", type: "column", label: "Column", only: "text", required: true },
      { key: "mode", type: "select", label: "Split by", options: [["delimiter", "Delimiter"], ["positions", "Character positions"], ["regex", "Regex capture groups"]], default: "delimiter" },
      { key: "by", type: "text", label: "Delimiter / positions / pattern (default: one space)", default: " ", required: true, help: "Positions: 3,6 splits after characters 3 and 6. Regex: one capture group per new column.", raw: true },
      { key: "into", type: "list", label: "New column names", placeholder: "First, Last", help: "Comma separated" },
      { key: "keep", type: "check", label: "Keep the original column", default: false },
    ],
  },
  merge: {
    label: "Merge columns",
    group: "Columns",
    fields: [
      { key: "columns", type: "columns", label: "Columns to merge (in order)", required: true, ordered: true },
      { key: "sep", type: "text", label: "Separator", default: " ", raw: true },
      { key: "into", type: "text", label: "New column name", required: true },
      { key: "keep", type: "check", label: "Keep the original columns", default: false },
    ],
  },
  rename: {
    label: "Rename columns",
    group: "Columns",
    fields: [{ key: "map", type: "mapping", label: "Rename", keyLabel: "Column", valueLabel: "New name", keyType: "column", required: true }],
  },
  drop_columns: {
    label: "Remove columns",
    group: "Columns",
    fields: [{ key: "columns", type: "columns", label: "Columns to remove", required: true }],
  },
  reorder: {
    label: "Reorder columns",
    group: "Columns",
    help: "Chosen columns move to the front in the order you pick them.",
    fields: [{ key: "columns", type: "columns", label: "Columns to move to the front", required: true, ordered: true }],
  },
  calc: {
    label: "Add calculated column",
    group: "Columns",
    fields: [
      { key: "name", type: "text", label: "New column name", required: true },
      { key: "formula", type: "textarea", label: "Formula", placeholder: "=[@Amount]*0.9", required: true },
    ],
  },
  standardize: {
    label: "Standardize values",
    group: "Clean",
    help: "Map variants to one canonical value, e.g. USA and U.S. to United States.",
    fields: [
      { key: "column", type: "column", label: "Column", only: "text", required: true },
      { key: "mapping", type: "mapping", label: "Replace", keyLabel: "Value", valueLabel: "With", keyType: "text" },
      { key: "fuzzy", type: "number", label: "Also merge near-identical spellings (0.8 to 1)", min: 0.8, max: 1, step: 0.01, placeholder: "off" },
    ],
    action: "similar",
  },
  outliers: {
    label: "Handle outliers",
    group: "Clean",
    fields: [
      { key: "column", type: "column", label: "Number column", only: "number", required: true },
      { key: "method", type: "select", label: "Method", options: [["iqr", "IQR (box plot fences)"], ["zscore", "Z-score"], ["percentile", "Percentile"]], default: "iqr" },
      { key: "threshold", type: "number", label: "Threshold", step: "any", placeholder: "IQR 1.5 · z-score 3 · percentile 0.99" },
      { key: "action", type: "select", label: "Action", options: [["flag", "Flag in a new column"], ["drop", "Remove rows"], ["cap", "Cap at the limit"]], default: "flag" },
    ],
  },
  unpivot: {
    label: "Unpivot columns",
    group: "Reshape",
    help: "Turn year-style columns (2019, 2020, ...) into rows.",
    fields: [
      { key: "id_columns", type: "columns", label: "Keep as is", allowEmpty: true },
      { key: "value_columns", type: "columns", label: "Columns to turn into rows", required: true },
      { key: "name", type: "text", label: "Name column", default: "Attribute" },
      { key: "value", type: "text", label: "Value column", default: "Value" },
    ],
  },
  pivot: {
    label: "Pivot rows to columns",
    group: "Reshape",
    fields: [
      { key: "index", type: "columns", label: "Group by", allowEmpty: true },
      { key: "column", type: "column", label: "Values become columns", required: true },
      { key: "values", type: "column", label: "Aggregate", required: true },
      { key: "agg", type: "select", label: "Using", options: [["sum", "Sum"], ["avg", "Average"], ["min", "Min"], ["max", "Max"], ["count", "Count"], ["median", "Median"], ["first", "First"]], default: "sum" },
    ],
  },
  sql: {
    label: "Custom SQL",
    group: "Reshape",
    help: "Write a SELECT over `input` (the previous step).",
    fields: [{ key: "sql", type: "textarea", label: "SQL", placeholder: "SELECT * FROM input WHERE ...", required: true, mono: true, default: "SELECT * FROM input" }],
  },
};

export const GROUPS = ["Clean", "Rows", "Type", "Columns", "Reshape"];

const list = (a) => (a || []).join(", ");

/** One-line summary shown under the step title. */
export function describeStep(s) {
  const col = (c) => (c ? c : "?");
  switch (s.op) {
    case "trim": return s.columns?.length ? list(s.columns) : "all text columns";
    case "case": return `${list(s.columns)} to ${s.to || "title"} case`;
    case "replace": return `${col(s.column)}: "${s.find ?? ""}" to "${s.with ?? ""}" (${s.match || "whole"})`;
    case "fill": return `${list(s.columns)}: ${s.strategy === "value" ? `"${s.value ?? ""}"` : s.strategy || "value"}`;
    case "drop_nulls": return s.columns?.length ? `blank ${list(s.columns)}` : "completely empty rows";
    case "dedupe": return s.columns?.length ? `same ${list(s.columns)}, keep ${s.keep || "first"}` : `identical rows, keep ${s.keep || "first"}`;
    case "filter": return s.formula ? s.formula : `${col(s.column)} ${s.criteria ?? ""}`;
    case "change_type": return `${col(s.column)} to ${s.to}${s.format ? ` (${s.format})` : ""}${s.decimal === "," ? " (decimal comma)" : ""}`;
    case "extract": return `${col(s.column)}: ${list(s.parts)}`;
    case "split": return `${col(s.column)} by "${s.by ?? ""}" into ${list(s.into) || "2 columns"}`;
    case "merge": return `${list(s.columns)} into ${s.into ?? "?"}`;
    case "rename": return Object.entries(s.map || {}).map(([a, b]) => `${a} to ${b}`).join(", ");
    case "drop_columns": return list(s.columns);
    case "reorder": return `${list(s.columns)} first`;
    case "calc": return `${s.name ?? "?"} ${s.formula ?? ""}`;
    case "standardize": {
      const n = Object.keys(s.mapping || {}).length;
      return `${col(s.column)}: ${n} value${n === 1 ? "" : "s"} mapped${s.fuzzy ? `, fuzzy ${s.fuzzy}` : ""}`;
    }
    case "outliers": return `${col(s.column)} ${s.method || "iqr"}: ${s.action || "flag"}`;
    case "unpivot": return `${list(s.value_columns)} into ${s.name || "Attribute"}/${s.value || "Value"}`;
    case "pivot": return `${s.agg || "sum"}(${col(s.values)}) by ${col(s.column)}`;
    case "sql": return (s.sql || "").replace(/\s+/g, " ").slice(0, 60);
    default: return "";
  }
}

export function stepTitle(s) {
  return OPS[s.op]?.label || s.op || "Unknown step";
}

// ---------------------------------------------------------------- step form

/**
 * Open the form for one transform.
 * @param {{op:string, step?:object, columns:{name:string,type:string}[], defaults?:object,
 *   preview:(step:object)=>Promise<object>, onSubmit:(step:object)=>void, submitLabel?:string, onSimilar?:(step:object)=>void}} o
 */
export function openStepForm(o) {
  const def = OPS[o.op];
  if (!def) return;
  const cols = o.columns || [];
  const kindOfCol = (n) => kindOf(cols.find((c) => c.name === n)?.type);
  const values = {};
  const init = def.parse && o.step ? def.parse(o.step) : o.step || {};
  for (const f of def.fields) {
    const v = init[f.key] ?? o.defaults?.[f.key] ?? f.default;
    values[f.key] = v === undefined ? (f.type === "columns" || f.type === "multi" || f.type === "list" ? [] : f.type === "check" ? false : f.type === "mapping" ? {} : "") : v;
  }
  if (!o.step) {
    // Pre-select the clicked column.
    const hint = o.defaults?.column;
    if (hint) {
      for (const f of def.fields) {
        if (f.type === "column" && !values[f.key]) values[f.key] = hint;
        if (f.type === "columns" && f.key !== "id_columns" && !values[f.key]?.length && f.key !== "index" && !f.allowEmpty) values[f.key] = [hint];
        if (f.type === "columns" && f.allowEmpty && !values[f.key]?.length && ["trim", "dedupe", "drop_nulls"].includes(o.op) && o.defaults?.preselect) values[f.key] = [hint];
      }
    }
  }
  for (const f of def.fields) {
    if (f.type === "column" && !values[f.key]) {
      const pool = cols.filter((c) => !f.only || kindOf(c.type) === f.only);
      values[f.key] = pool[0]?.name || cols[0]?.name || "";
    }
  }

  const dlg = el("dialog", "modal-dialog cl-dialog cl-form");
  dlg.setAttribute("aria-label", def.label);
  dlg.dataset.op = o.op;
  const head = el("div", "modal-header");
  const h = el("h2", "");
  h.append(icon(o.op), document.createTextNode(` ${def.label}`));
  const x = el("button", "btn btn-ghost btn-sm", "✕");
  x.type = "button";
  x.setAttribute("aria-label", "Close");
  head.append(h, x);
  const body = el("div", "modal-body cl-form-body");
  if (def.help) body.appendChild(el("p", "cl-form-help", def.help));
  const fieldsEl = el("div", "cl-fields");
  body.appendChild(fieldsEl);
  const previewEl = el("div", "cl-form-preview");
  body.appendChild(previewEl);
  const foot = el("div", "modal-footer");
  const cancel = el("button", "btn btn-secondary", "Cancel");
  cancel.type = "button";
  const submit = el("button", "btn btn-primary", o.submitLabel || (o.step ? "Update step" : "Apply step"));
  submit.type = "button";
  submit.dataset.act = "form-ok";
  foot.append(cancel, submit);
  dlg.append(head, body, foot);

  const build = () => {
    const step = { op: o.op };
    for (const f of def.fields) {
      if (f.virtual) continue;
      if (f.show && !f.show(values)) continue;
      let v = values[f.key];
      if (f.type === "number") {
        if (v === "" || v == null || Number.isNaN(Number(v))) continue;
        v = Number(v);
      } else if (f.type === "text" || f.type === "textarea") {
        if (!f.raw && typeof v === "string") v = v.trim();
        if (v === "" && !f.raw) continue;
        if (v === "" && f.raw && f.key !== "sep") continue;
      } else if (f.type === "columns" || f.type === "list" || f.type === "multi") {
        if (!v.length) continue;
      } else if (f.type === "mapping") {
        const keys = Object.keys(v).filter((k) => k !== "");
        if (!keys.length) {
          if (f.required) continue;
          continue;
        }
        v = Object.fromEntries(keys.map((k) => [k, v[k]]));
      } else if (f.type === "select" && v === "") continue;
      step[f.key] = v;
    }
    for (const k of ["note", "enabled"]) if (o.step && o.step[k] !== undefined) step[k] = o.step[k];
    return step;
  };

  const missing = () => {
    for (const f of def.fields) {
      if (f.show && !f.show(values)) continue;
      const v = values[f.key];
      if (f.required) {
        if (f.type === "columns" || f.type === "multi" || f.type === "list") {
          if (!v.length) return f.label;
        } else if (f.type === "mapping") {
          if (!Object.keys(v).some((k) => k !== "")) return f.label;
        } else if (v === "" || v == null) return f.label;
      }
    }
    return null;
  };

  let timer = null;
  let token = 0;
  const refreshPreview = () => {
    clearTimeout(timer);
    const gap = missing();
    submit.disabled = !!gap;
    if (gap) {
      previewEl.replaceChildren(el("div", "cl-prev-hint", `Fill in "${gap}" to preview.`));
      return;
    }
    previewEl.replaceChildren(el("div", "cl-prev-hint", "Previewing..."));
    timer = setTimeout(async () => {
      const t = ++token;
      try {
        const p = await o.preview(build());
        if (t === token) renderMiniPreview(previewEl, p);
      } catch (e) {
        if (t === token) previewEl.replaceChildren(el("div", "cl-prev-err", e.message));
      }
    }, 280);
  };

  const renderFields = () => {
    fieldsEl.replaceChildren();
    for (const f of def.fields) {
      if (f.show && !f.show(values)) continue;
      const row = el("div", `cl-field cl-f-${f.type}`);
      const id = `clf-${o.op}-${f.key}`;
      if (f.type !== "check") {
        const lab = el("label", "field-label", f.label);
        lab.htmlFor = id;
        row.appendChild(lab);
      }
      const set = (v, rerender = false) => {
        values[f.key] = v;
        if (rerender) renderFields();
        refreshPreview();
      };
      if (f.type === "column") {
        const sel = el("select", "select");
        sel.id = id;
        for (const c of cols) {
          if (f.only && kindOf(c.type) !== f.only && c.name !== values[f.key]) continue;
          const op = el("option", "", c.name);
          op.value = c.name;
          sel.appendChild(op);
        }
        sel.value = values[f.key];
        sel.addEventListener("change", () => {
          if (o.op === "change_type" && !o.step) Object.assign(values, o.typeHint?.(sel.value) || {});
          set(sel.value, o.op === "change_type");
        });
        row.appendChild(sel);
      } else if (f.type === "columns") {
        row.appendChild(columnPicker(f, id, cols, values[f.key], kindOfCol, (v) => set(v)));
      } else if (f.type === "select") {
        const sel = el("select", "select");
        sel.id = id;
        for (const [v, l] of f.options) {
          const op = el("option", "", l);
          op.value = v;
          sel.appendChild(op);
        }
        sel.value = values[f.key];
        sel.addEventListener("change", () => set(sel.value, true));
        row.appendChild(sel);
      } else if (f.type === "check") {
        const lab = el("label", "cl-check");
        const cb = document.createElement("input");
        cb.type = "checkbox";
        cb.id = id;
        cb.checked = !!values[f.key];
        cb.addEventListener("change", () => set(cb.checked));
        lab.append(cb, document.createTextNode(f.label));
        row.appendChild(lab);
      } else if (f.type === "multi") {
        const box = el("div", "cl-multi");
        for (const [v, l] of f.options) {
          const lab = el("label", "cl-check");
          const cb = document.createElement("input");
          cb.type = "checkbox";
          cb.checked = values[f.key].includes(v);
          cb.addEventListener("change", () => {
            const cur = new Set(values[f.key]);
            if (cb.checked) cur.add(v);
            else cur.delete(v);
            set(f.options.map((x) => x[0]).filter((k) => cur.has(k)));
          });
          lab.append(cb, document.createTextNode(l));
          box.appendChild(lab);
        }
        row.appendChild(box);
      } else if (f.type === "mapping") {
        row.appendChild(mappingEditor(f, id, cols, values[f.key], (v) => set(v)));
      } else if (f.type === "textarea") {
        const ta = el("textarea", `input cl-ta${f.mono ? " mono" : ""}`);
        ta.id = id;
        ta.rows = 3;
        ta.spellcheck = false;
        ta.placeholder = f.placeholder || "";
        ta.value = values[f.key];
        ta.addEventListener("input", () => set(ta.value));
        row.appendChild(ta);
      } else {
        const inp = el("input", "input");
        inp.id = id;
        inp.spellcheck = false;
        inp.autocomplete = "off";
        inp.placeholder = f.placeholder || "";
        if (f.type === "number") {
          inp.type = "number";
          if (f.min != null) inp.min = f.min;
          if (f.max != null) inp.max = f.max;
          if (f.step != null) inp.step = f.step;
        }
        inp.value = f.type === "list" ? list(values[f.key]) : values[f.key] ?? "";
        inp.addEventListener("input", () => {
          if (f.type === "list") set(inp.value.split(",").map((s) => s.trim()).filter(Boolean));
          else set(inp.value);
        });
        row.appendChild(inp);
      }
      if (f.help) row.appendChild(el("div", "cl-field-help", f.help));
      fieldsEl.appendChild(row);
    }
    if (def.action === "similar" && o.onSimilar) {
      const b = el("button", "btn btn-secondary btn-sm", "Find similar values...");
      b.type = "button";
      b.dataset.act = "similar";
      b.addEventListener("click", () => {
        dlg.close();
        o.onSimilar(build());
      });
      fieldsEl.appendChild(b);
    }
  };

  document.body.appendChild(dlg);
  renderFields();
  refreshPreview();
  const close = () => dlg.close();
  x.addEventListener("click", close);
  cancel.addEventListener("click", close);
  submit.addEventListener("click", () => {
    if (missing()) return;
    const step = build();
    close();
    o.onSubmit(step);
  });
  dlg.addEventListener("keydown", (ev) => {
    if (ev.key === "Enter" && (ev.metaKey || ev.ctrlKey) && !submit.disabled) submit.click();
  });
  dlg.addEventListener("close", () => {
    clearTimeout(timer);
    token++;
    dlg.remove();
  });
  dlg.showModal();
  dlg.querySelector("select, input:not([type=checkbox]), textarea")?.focus();
}

function columnPicker(f, id, cols, selected, kindOfCol, onChange) {
  const wrap = el("div", "cl-picker");
  wrap.id = id;
  const pool = cols.filter((c) => !f.only || kindOfCol(c.name) === f.only || selected.includes(c.name));
  if (pool.length > 10) {
    const s = el("input", "input input-sm");
    s.placeholder = "Search columns";
    s.addEventListener("input", () => {
      const q = s.value.toLowerCase();
      wrap.querySelectorAll(".cl-pick").forEach((l) => (l.hidden = !!q && !l.dataset.name.toLowerCase().includes(q)));
    });
    wrap.appendChild(s);
  }
  const box = el("div", "cl-pick-list");
  let sel = [...selected];
  const lab = (c) => {
    const l = el("label", "cl-pick cl-check");
    l.dataset.name = c.name;
    const cb = document.createElement("input");
    cb.type = "checkbox";
    cb.checked = sel.includes(c.name);
    cb.addEventListener("change", () => {
      if (cb.checked) {
        if (!sel.includes(c.name)) sel.push(c.name);
      } else sel = sel.filter((n) => n !== c.name);
      if (!f.ordered) sel = cols.map((x) => x.name).filter((n) => sel.includes(n));
      onChange([...sel]);
      if (f.ordered) badge();
    });
    l.append(cb, el("span", "", c.name), el("small", "muted", kindOf(c.type)));
    if (f.ordered) {
      const b = el("span", "cl-order");
      l.appendChild(b);
    }
    return l;
  };
  const badge = () => {
    box.querySelectorAll(".cl-pick").forEach((l) => {
      const i = sel.indexOf(l.dataset.name);
      const b = l.querySelector(".cl-order");
      if (b) b.textContent = i >= 0 ? String(i + 1) : "";
    });
  };
  pool.forEach((c) => box.appendChild(lab(c)));
  wrap.appendChild(box);
  if (f.ordered) badge();
  return wrap;
}

function mappingEditor(f, id, cols, map, onChange) {
  const wrap = el("div", "cl-map");
  wrap.id = id;
  let rows = Object.entries(map);
  if (!rows.length) rows = [["", ""]];
  const commit = () => onChange(Object.fromEntries(rows.filter(([k]) => k !== "")));
  const render = () => {
    wrap.replaceChildren();
    const hd = el("div", "cl-map-head");
    hd.append(el("span", "", f.keyLabel), el("span", "", f.valueLabel), el("span", ""));
    wrap.appendChild(hd);
    rows.forEach((r, i) => {
      const row = el("div", "cl-map-row");
      let k;
      if (f.keyType === "column") {
        k = el("select", "select select-sm");
        const blank = el("option", "", "Choose...");
        blank.value = "";
        k.appendChild(blank);
        for (const c of cols) {
          const op = el("option", "", c.name);
          op.value = c.name;
          k.appendChild(op);
        }
        k.value = r[0];
        k.addEventListener("change", () => {
          r[0] = k.value;
          commit();
        });
      } else {
        k = el("input", "input input-sm");
        k.value = r[0];
        k.addEventListener("input", () => {
          r[0] = k.value;
          commit();
        });
      }
      const v = el("input", "input input-sm");
      v.value = r[1];
      v.addEventListener("input", () => {
        r[1] = v.value;
        commit();
      });
      const del = el("button", "btn btn-ghost btn-sm", "×");
      del.type = "button";
      del.setAttribute("aria-label", "Remove row");
      del.addEventListener("click", () => {
        rows.splice(i, 1);
        if (!rows.length) rows = [["", ""]];
        render();
        commit();
      });
      row.append(k, v, del);
      wrap.appendChild(row);
    });
    const add = el("button", "btn btn-ghost btn-sm", "+ Add row");
    add.type = "button";
    add.addEventListener("click", () => {
      rows.push(["", ""]);
      render();
    });
    wrap.appendChild(add);
  };
  render();
  return wrap;
}

/** Affected-row count plus a before/after mini table. */
export function renderMiniPreview(root, p) {
  root.replaceChildren();
  const err = p.steps?.find((s) => s.error);
  if (err) {
    root.appendChild(el("div", "cl-prev-err", err.error));
    return;
  }
  const head = el("div", "cl-prev-head");
  const n = p.affected;
  const total = p.row_count;
  const sel = p.steps?.[p.shown_upto];
  let msg;
  const addedCols = p.columns.filter((c) => c.new).length;
  if (addedCols && !n) msg = `Adds ${addedCols} new column${addedCols === 1 ? "" : "s"} to ${Number(total).toLocaleString()} rows`;
  else if (p.changed && n != null) msg = `${Number(n).toLocaleString()} of ${Number(total).toLocaleString()} rows change`;
  else if (sel && sel.rows_removed) msg = `${Number(sel.rows_removed).toLocaleString()} rows removed, ${Number(total).toLocaleString()} remain`;
  else msg = `${Number(total).toLocaleString()} rows`;
  head.append(el("strong", "cl-prev-count", msg));
  root.appendChild(head);
  for (const w of p.warnings || []) root.appendChild(el("div", "cl-prev-err", w));
  const cols = p.columns;
  let idxs = [];
  let sample = [];
  if (p.changed) {
    const set = new Set();
    p.changed.forEach((r) => r.forEach(([i]) => set.add(i)));
    idxs = [...set].slice(0, 5);
    p.changed.forEach((r, ri) => {
      if (r.length && sample.length < 6) sample.push(ri);
    });
  }
  const newIdx = cols.map((c, i) => (c.new ? i : -1)).filter((i) => i >= 0);
  if (!idxs.length) idxs = newIdx.slice(0, 5);
  if (!idxs.length) idxs = cols.map((_, i) => i).slice(0, 5);
  if (!sample.length) sample = p.rows.slice(0, 6).map((_, i) => i);
  if (!sample.length) {
    root.appendChild(el("div", "cl-prev-hint", "No rows to show."));
    return;
  }
  const t = el("table", "cl-mini");
  const thead = el("thead");
  const tr = el("tr");
  idxs.forEach((i) => tr.appendChild(el("th", cols[i].new ? "new" : "", cols[i].name)));
  thead.appendChild(tr);
  t.appendChild(thead);
  const tb = el("tbody");
  for (const ri of sample) {
    const r = el("tr");
    for (const i of idxs) {
      const td = el("td");
      const ch = p.changed?.[ri]?.find(([ci]) => ci === i);
      if (ch) {
        td.className = "chg";
        const before = el("span", "cl-was", ch[1] == null ? "null" : String(ch[1]));
        td.append(before, document.createTextNode(" → "), el("span", "cl-now", fmtCell(p.rows[ri][i])));
      } else {
        td.textContent = fmtCell(p.rows[ri][i]);
      }
      r.appendChild(td);
    }
    tb.appendChild(r);
  }
  t.appendChild(tb);
  root.appendChild(t);
}

function fmtCell(v) {
  if (v == null) return "null";
  if (typeof v === "number") return fmtNum(v);
  return String(v);
}

// ---------------------------------------------------------------- applied steps list

/**
 * Render the Applied Steps list.
 * h: {onSelect(i), onToggle(i), onEdit(i), onDelete(i), onMove(from,to)}
 */
export function renderSteps(root, { source, sourceRows, steps, preview, selected, h }) {
  root.replaceChildren();
  const src = el("li", `cl-step cl-step-source${selected === -1 ? " selected" : ""}`);
  src.dataset.index = "-1";
  const sb = el("button", "cl-step-main");
  sb.type = "button";
  sb.append(icon("source"));
  const st = el("span", "cl-step-text");
  st.append(el("span", "cl-step-title", `Source: ${source}`), el("span", "cl-step-sub", sourceRows != null ? `${Number(sourceRows).toLocaleString()} rows` : ""));
  sb.appendChild(st);
  sb.addEventListener("click", () => h.onSelect(-1));
  src.appendChild(sb);
  root.appendChild(src);
  if (!steps.length) {
    const li = el("li", "cl-steps-empty");
    li.append(el("strong", "", "No steps yet"), el("span", "muted", "Apply a suggested fix or pick a transform from the toolbar. Right-click a column header for column actions."));
    root.appendChild(li);
  }
  steps.forEach((s, i) => {
    const info = preview?.steps?.[i];
    const li = el("li", "cl-step");
    li.dataset.index = String(i);
    li.dataset.op = s.op;
    li.draggable = true;
    if (selected === i) li.classList.add("selected");
    if (s.enabled === false) li.classList.add("disabled");
    if (info?.error) li.classList.add("failed");
    if (info?.skipped) li.classList.add("skipped");
    const grip = el("span", "cl-grip", "⋮⋮");
    grip.setAttribute("aria-hidden", "true");
    const main = el("button", "cl-step-main");
    main.type = "button";
    main.append(icon(s.op));
    const txt = el("span", "cl-step-text");
    txt.append(el("span", "cl-step-title", `${i + 1}. ${stepTitle(s)}`), el("span", "cl-step-sub", describeStep(s)));
    main.appendChild(txt);
    if (info && info.rows_after != null && s.enabled !== false) {
      const c = el("span", "cl-step-count", Number(info.rows_after).toLocaleString());
      if (info.rows_removed) {
        const d = el("small", "cl-delta", `-${Number(info.rows_removed).toLocaleString()}`);
        c.appendChild(d);
      }
      c.title = `${Number(info.rows_after).toLocaleString()} rows after this step`;
      main.appendChild(c);
    }
    main.addEventListener("click", () => h.onSelect(i));
    const act = el("span", "cl-step-act");
    const btn = (label, glyph, title, fn, cls = "") => {
      const b = el("button", `cl-iconbtn ${cls}`, glyph);
      b.type = "button";
      b.title = title;
      b.setAttribute("aria-label", `${title} (step ${i + 1})`);
      b.dataset.act = label;
      b.addEventListener("click", (ev) => {
        ev.stopPropagation();
        fn(i);
      });
      return b;
    };
    act.append(
      btn("toggle", s.enabled === false ? "○" : "●", s.enabled === false ? "Enable step" : "Disable step", h.onToggle),
      btn("edit", "✎", "Edit step", h.onEdit),
      btn("delete", "×", "Delete step", h.onDelete, "danger")
    );
    li.append(grip, main, act);
    if (info?.error) {
      const e = el("div", "cl-step-error");
      e.setAttribute("role", "alert");
      e.textContent = info.error;
      li.appendChild(e);
    } else if (info?.skipped) {
      li.appendChild(el("div", "cl-step-skipped", "Skipped because an earlier step failed"));
    }
    // drag to reorder
    li.addEventListener("dragstart", (ev) => {
      ev.dataTransfer.setData("text/plain", String(i));
      ev.dataTransfer.effectAllowed = "move";
      li.classList.add("dragging");
    });
    li.addEventListener("dragend", () => {
      li.classList.remove("dragging");
      root.querySelectorAll(".drop-before,.drop-after").forEach((e) => e.classList.remove("drop-before", "drop-after"));
    });
    li.addEventListener("dragover", (ev) => {
      ev.preventDefault();
      const r = li.getBoundingClientRect();
      const after = ev.clientY > r.top + r.height / 2;
      li.classList.toggle("drop-after", after);
      li.classList.toggle("drop-before", !after);
    });
    li.addEventListener("dragleave", () => li.classList.remove("drop-before", "drop-after"));
    li.addEventListener("drop", (ev) => {
      ev.preventDefault();
      const from = Number(ev.dataTransfer.getData("text/plain"));
      const r = li.getBoundingClientRect();
      const after = ev.clientY > r.top + r.height / 2;
      li.classList.remove("drop-before", "drop-after");
      let to = i + (after ? 1 : 0);
      if (from < to) to -= 1;
      if (!Number.isNaN(from) && from !== to) h.onMove(from, to);
    });
    li.addEventListener("keydown", (ev) => {
      if (ev.altKey && (ev.key === "ArrowUp" || ev.key === "ArrowDown")) {
        ev.preventDefault();
        const to = i + (ev.key === "ArrowUp" ? -1 : 1);
        if (to >= 0 && to < steps.length) h.onMove(i, to);
      }
    });
    root.appendChild(li);
  });
}
