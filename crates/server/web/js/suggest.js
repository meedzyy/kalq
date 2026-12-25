// Dataset-aware suggestions: formula examples and one-click charts built from the table's
// actual columns and sample values.

import { isNumericType } from "./api.js";
import { isYearLikeColumn } from "./format.js";

const isText = (ty = "") => /CHAR|TEXT|STRING/i.test(String(ty));

const plain = (s) => /^[A-Za-z_][A-Za-z0-9_]*$/.test(s);
const colRef = (table, name) => `${table}[${name}]`;
const rowRef = (name) => (plain(name) ? `[@${name}]` : `[@[${name}]]`);
const quote = (v) => `"${String(v).replace(/"/g, '""')}"`;

function classify(columns, rows) {
  const nums = [];
  const texts = [];
  const years = [];
  columns.forEach((c, i) => {
    if (isNumericType(c.type)) {
      (isYearLikeColumn(c, rows, i) ? years : nums).push({ ...c, idx: i });
    } else if (isText(c.type)) {
      texts.push({ ...c, idx: i });
    }
  });
  return { nums, texts, years };
}

const MEASURE_HINT = /revenue|amount|sales|price|cost|total|value|income|profit|spend/i;

/** The most "measure-like" numeric column: money-ish names first, otherwise the first one. */
function pickMeasure(nums) {
  return nums.find((n) => MEASURE_HINT.test(n.name)) || nums[0];
}

function distinct(rows, idx, cap = 50) {
  const seen = new Map();
  for (const r of rows) {
    const v = r[idx];
    if (v === null || v === undefined || v === "") continue;
    seen.set(v, (seen.get(v) || 0) + 1);
    if (seen.size > cap) break;
  }
  return seen;
}

/** `[{label, formula}]`; the first entry is the one shown as the placeholder. */
export function formulaSuggestions(table, columns, rows) {
  if (!table || !columns?.length) return [];
  const { nums, texts } = classify(columns, rows);
  const out = [];
  const text = texts.find((t) => distinct(rows, t.idx).size > 0);
  const sample = text ? [...distinct(rows, text.idx).keys()][0] : null;
  const num = pickMeasure(nums);
  if (num && text) {
    out.push({
      label: `Sum of ${num.name} where ${text.name} is ${sample}`,
      formula: `=SUMIFS(${colRef(table, num.name)}, ${colRef(table, text.name)}, ${quote(sample)})`,
    });
  }
  if (num) {
    out.push({ label: `Total ${num.name}`, formula: `=SUM(${colRef(table, num.name)})` });
    out.push({ label: `Average ${num.name}`, formula: `=AVERAGE(${colRef(table, num.name)})` });
  }
  if (text) {
    out.push({
      label: `Count rows where ${text.name} is ${sample}`,
      formula: `=COUNTIFS(${colRef(table, text.name)}, ${quote(sample)})`,
    });
  }
  if (num) {
    out.push({ label: `New column: ${num.name} + 10%`, formula: `=${rowRef(num.name)}*1.1` });
  }
  if (!out.length) {
    out.push({ label: `Count of ${columns[0].name}`, formula: `=COUNT(${colRef(table, columns[0].name)})` });
  }
  return out.slice(0, 5);
}

/** Up to 3 `{label, title, spec}` one-click chart ideas for a freshly imported table. */
export function chartSuggestions(table, columns, rows) {
  if (!table || !columns?.length) return [];
  const { nums, texts, years } = classify(columns, rows);
  const out = [];
  const cat = texts.find((t) => {
    const n = distinct(rows, t.idx).size;
    return n >= 2 && n <= 24;
  });
  const m = pickMeasure(nums);
  if (cat && m) {
    const title = `${m.name} by ${cat.name}`;
    out.push({
      label: title,
      title,
      mark: "bar",
      spec: {
        mark: "bar",
        title,
        encodings: { x: { field: cat.name }, y: { field: m.name, aggregate: "sum" } },
      },
    });
  }
  const yr = years[0];
  if (yr && m) {
    const title = `${m.name} over ${yr.name}`;
    out.push({
      label: title,
      title,
      mark: "line",
      spec: {
        mark: "line",
        title,
        encodings: { x: { field: yr.name }, y: { field: m.name, aggregate: "sum" } },
      },
    });
  }
  if (nums.length >= 2) {
    const [a, b] = nums;
    const title = `${b.name} vs ${a.name}`;
    out.push({
      label: title,
      title,
      mark: "scatter",
      spec: { mark: "scatter", title, encodings: { x: { field: a.name }, y: { field: b.name } } },
    });
  }
  if (!out.length && cat) {
    const title = `Rows by ${cat.name}`;
    out.push({
      label: title,
      title,
      mark: "bar",
      spec: {
        mark: "bar",
        title,
        encodings: { x: { field: cat.name }, y: { field: cat.name, aggregate: "count" } },
      },
    });
  }
  return out.slice(0, 3);
}

const FUNCTION_WORDS = [
  [/\b(sum|total|add up|adding)\b/i, "SUM"],
  [/\b(average|avg|mean)\b/i, "AVERAGE"],
  [/\b(how many|count|number of)\b/i, "COUNT"],
  [/\b(maximum|max|highest|largest|biggest)\b/i, "MAX"],
  [/\b(minimum|min|lowest|smallest)\b/i, "MIN"],
  [/\bmedian\b/i, "MEDIAN"],
];

const words = (s) => String(s).toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean);

/**
 * Friendly guide for plain-English text typed into the formula bar ("sum of money amount").
 * Pure keyword matching against function names and the table's columns; no AI.
 * Returns `{ message, formula }` (formula may be null), or null when the text is not prose.
 */
export function guideFromText(text, table, columns = []) {
  const t = String(text || "").trim();
  if (!t || t.startsWith("=") || /[()[\]{}<>=+*/^]/.test(t) || !/^[\p{L}][\p{L}\p{N}'’ _-]*$/u.test(t)) return null;
  const tw = words(t);
  const fn = FUNCTION_WORDS.find(([re]) => re.test(t))?.[1] || null;
  // best column: every word of its name appears in the text (longest wins), else the most shared words
  let best = null;
  for (const c of columns) {
    const cw = words(c.name);
    if (!cw.length) continue;
    const shared = cw.filter((w) => tw.includes(w) || tw.includes(w.replace(/s$/, ""))).length;
    if (!shared) continue;
    const score = (shared === cw.length ? 100 : 0) + shared * 10 + cw.join("").length / 100;
    if (!best || score > best.score) best = { col: c, score };
  }
  if (!fn && !best && tw.length < 3) return null; // too short to be a sentence; run it as typed
  const example = (f, col) => `=${f}(${colRef(table || "Table", col.name)})`;
  const col = best?.col || columns.find((c) => isNumericType(c.type)) || columns[0];
  const numeric = col && isNumericType(col.type);
  const useFn = fn || (numeric ? "SUM" : "COUNT");
  const formula = col ? example(!numeric && useFn !== "COUNT" ? "COUNT" : useFn, col) : null;
  const base = `Formulas start with "=" and use function names, so "${t}" is not a formula yet.`;
  return {
    message: formula ? `${base} Did you mean` : `${base} For example =SUM(Table[Column]).`,
    formula,
  };
}
