// Display-only number formatting and the one type vocabulary shared by the grid, the chart builder,
// the dashboard and the model view. Numbers get typography of their own: tabular figures (CSS),
// compact notation for magnitude (1.36 T), one precision per column, a true minus sign, and never a
// unit (currency, %) the data does not carry.

const YEAR_NAME = /(^|[^a-z])(year|yr|period|fy|fiscal[_ ]?year)([^a-z]|$)/i;
const MINUS = "−";
const THIN = " ";

/** Remove binary float artefacts (38558.969999999994 -> 38558.97). */
export function cleanFloat(v) {
  return Number.isFinite(v) && !Number.isSafeInteger(v) ? Number(v.toPrecision(12)) : v;
}

const trueMinus = (s) => (s.startsWith("-") ? MINUS + s.slice(1) : s);

/** Locale-formatted number: grouped, rounded for display, no float artefacts. */
export function formatDisplayNumber(val, { grouping = true } = {}) {
  if (typeof val !== "number" || !Number.isFinite(val)) return String(val);
  const v = cleanFloat(val);
  if (Number.isInteger(v)) {
    return v.toLocaleString(undefined, { useGrouping: grouping, maximumFractionDigits: 0 });
  }
  const max = Math.abs(v) >= 1000 ? 2 : 4;
  return v.toLocaleString(undefined, { useGrouping: grouping, maximumFractionDigits: max });
}

const UNITS = [
  [1e15, "Q"],
  [1e12, "T"],
  [1e9, "B"],
  [1e6, "M"],
  [1e3, "k"],
];

/** Compact notation with three significant digits and a thin space before the unit: 1.36 T, 952 k. */
export function formatCompact(val) {
  if (typeof val !== "number" || !Number.isFinite(val)) return String(val);
  const a = Math.abs(val);
  for (const [div, unit] of UNITS) {
    if (a >= div * 0.9995) {
      const n = val / div;
      const digits = Math.abs(n) >= 100 ? 0 : Math.abs(n) >= 10 ? 1 : 2;
      return trueMinus(n.toLocaleString(undefined, { minimumFractionDigits: digits, maximumFractionDigits: digits })) + THIN + unit;
    }
  }
  return trueMinus(val.toLocaleString(undefined, { maximumFractionDigits: a >= 100 ? 1 : 2 }));
}

/** Full-precision text for tooltips and the status bar. */
export function formatFull(val) {
  if (typeof val !== "number" || !Number.isFinite(val)) return String(val);
  const v = cleanFloat(val);
  return trueMinus(v.toLocaleString(undefined, { maximumFractionDigits: 10 }));
}

function decimalsOf(v) {
  const s = String(cleanFloat(v));
  if (/e-/i.test(s)) return 6;
  const i = s.indexOf(".");
  return i < 0 ? 0 : s.length - i - 1;
}

/**
 * Pick one display rule for a numeric column from a sample of its values:
 * - `compact` when the magnitudes reach millions (1.36 T, 952 k),
 * - otherwise grouped with a fixed number of decimals for the whole column (aligned figures).
 */
export function columnNumberFormat(values, { integer = false } = {}) {
  let maxAbs = 0;
  let decimals = 0;
  let seen = 0;
  for (const v of values) {
    if (typeof v !== "number" || !Number.isFinite(v)) continue;
    seen += 1;
    const a = Math.abs(v);
    if (a > maxAbs) maxAbs = a;
    if (!integer && decimals < 6) decimals = Math.max(decimals, decimalsOf(v));
  }
  if (!seen) return { kind: "plain" };
  if (maxAbs >= 1e6) return { kind: "compact" };
  const cap = maxAbs >= 1000 ? 2 : maxAbs >= 1 ? 3 : 4;
  return { kind: "fixed", decimals: integer ? 0 : Math.min(decimals, cap) };
}

/** Format one value with a column rule from `columnNumberFormat`. */
export function formatWithRule(val, rule) {
  if (typeof val !== "number" || !Number.isFinite(val)) return String(val);
  if (rule?.kind === "compact") return formatCompact(val);
  if (rule?.kind === "fixed") {
    const d = rule.decimals;
    return trueMinus(cleanFloat(val).toLocaleString(undefined, { minimumFractionDigits: d, maximumFractionDigits: d }));
  }
  return trueMinus(formatDisplayNumber(val));
}

/**
 * Drop units the data does not carry. Server suggestions guess currency from a column *name*
 * ("Money Amount" -> USD); a guessed unit is a wrong answer, so only user-set formats may carry one.
 */
export function stripInferredUnits(suggested = {}) {
  const out = {};
  for (const [k, f] of Object.entries(suggested || {})) {
    if (!f || f.kind === "currency" || f.kind === "percent") continue;
    out[k] = f;
  }
  return out;
}

// ------------------------------------------------------------------------------- type vocabulary

/**
 * One name per type everywhere in the UI: text, int, decimal, date, bool.
 * `icon` is a short glyph for compact badges; `label` is the word shown next to it.
 */
export function typeInfo(ty = "") {
  const u = String(ty).toUpperCase();
  if (/BOOL/.test(u)) return { key: "bool", label: "bool", icon: "◐" };
  if (/INTERVAL/.test(u)) return { key: "text", label: "text", icon: "Aa" };
  if (/DATE|TIME/.test(u)) return { key: "date", label: "date", icon: "◷" };
  if (/INT/.test(u)) return { key: "int", label: "int", icon: "#" };
  if (/DOUBLE|FLOAT|REAL|DECIMAL|NUMERIC/.test(u)) return { key: "decimal", label: "decimal", icon: "#.#" };
  return { key: "text", label: "text", icon: "Aa" };
}

export const typeLabel = (ty) => typeInfo(ty).label;

export function isYearName(name = "") {
  return YEAR_NAME.test(String(name));
}

/**
 * A year-like column holds calendar years: integer type, and either named year/yr/period
 * or every non-null value is an integer between 1000 and 2999.
 */
export function isYearLikeColumn(col, rows, idx) {
  if (!/INT/i.test(String(col?.type || ""))) return false;
  let seen = 0;
  let allInRange = true;
  for (const row of rows || []) {
    const v = row[idx];
    if (v === null || v === undefined) continue;
    const n = typeof v === "number" ? v : Number(v);
    if (!Number.isInteger(n)) return false;
    seen += 1;
    if (n < 1000 || n > 2999) allInRange = false;
  }
  if (isYearName(col.name)) return true;
  return seen > 0 && allInRange;
}

const DATE_ORDER_LABEL = { dmy: "day-first", mdy: "month-first", ymd: "year-first" };

/** Import summary note on text dates read as dates, e.g. "dates: Order Date day-first". */
export function importDatesNote(res) {
  const dates = Array.isArray(res?.dates) ? res.dates : [];
  if (!dates.length) return "";
  return "dates: " + dates.map((d) => `${d.column} ${DATE_ORDER_LABEL[d.order] || d.order}`).join(", ");
}

/** Import warnings about single columns ("column 'id': …"), at most three. */
export function importWarningsNote(res) {
  const all = (Array.isArray(res?.warnings) ? res.warnings : []).filter((w) => typeof w === "string" && w.includes(", column '"));
  const shown = all.slice(0, 3).map((w) => w.replace(/^table '.*?', /, ""));
  if (all.length > 3) shown.push(`and ${all.length - 3} more`);
  return shown.join("; ");
}
