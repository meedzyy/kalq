// Pure helpers for custom visual types (no DOM, no fetch): icon sanitising, the {{slot.<id>}}
// template fill and the preview query. Shared by the editor and the Node unit tests.

const SQL_AGG = { sum: "SUM", mean: "AVG", count: "COUNT", min: "MIN", max: "MAX", median: "MEDIAN" };

/**
 * Safe `src` for a visual's icon: only SVG is accepted, and only as an <img> data URI (never parsed
 * into the page), so a project-supplied icon cannot run script.
 */
export function visualIconSrc(icon) {
  if (!icon || typeof icon !== "string") return null;
  const t = icon.trim();
  if (t.startsWith("data:image/svg+xml")) return t;
  if (/^<svg[\s>]/i.test(t)) return `data:image/svg+xml,${encodeURIComponent(t)}`;
  return null;
}

/** Theme colours the server substitutes for {{theme.<key>}} (mirrors kalq-viz theme_tokens). */
export const THEME_TOKENS = {
  text: ["#334155", "#dce2ed"],
  muted: ["#64748b", "#94a3b8"],
  axis: ["#cbd5e1", "#475569"],
  grid: ["#e2e8f0", "#283244"],
  surface: ["#ffffff", "#18202d"],
  accent: ["#3A6FB0", "#6DB0F4"],
  accent2: ["#E39A35", "#F0B45A"],
  positive: ["#2C9E83", "#4FC3A1"],
  negative: ["#C95A49", "#F28979"],
  neutral: ["#94a3b8", "#64748b"],
};

/** Replace {{slot.<id>}} with the bound field titles and {{theme.<key>}} with theme colours. */
export function fillTemplate(text, titles, dark = false) {
  return String(text)
    .replace(/\{\{\s*slot\.([A-Za-z0-9_]+)\s*\}\}/g, (m, id) =>
      titles[id] !== undefined ? JSON.stringify(String(titles[id])).slice(1, -1) : id
    )
    .replace(/\{\{\s*theme\.([A-Za-z0-9_]+)\s*\}\}/g, (m, k) => (THEME_TOKENS[k] ? THEME_TOKENS[k][dark ? 1 : 0] : m));
}

/** SQL that returns one column per bound slot, aliased to the slot id (grouped when any slot aggregates). */
export function previewSql(source, slots, bindings, limit = 400) {
  const q = (s) => `"${String(s).replace(/"/g, '""')}"`;
  const from = source.kind === "sql" ? `(${source.sql}) AS _src` : q(source.name);
  const bound = slots.filter((s) => bindings[s.id]);
  if (!bound.length) return null;
  const aggs = bound.filter((s) => SQL_AGG[s.aggregate]);
  const sel = bound.map((s) => {
    const f = q(bindings[s.id]);
    const a = SQL_AGG[s.aggregate];
    return `${a ? `${a}(${f})` : f} AS ${q(s.id)}`;
  });
  const dims = bound.filter((s) => !SQL_AGG[s.aggregate]).map((s) => q(bindings[s.id]));
  let sql = `SELECT ${sel.join(", ")} FROM ${from}`;
  if (aggs.length && dims.length) sql += ` GROUP BY ${dims.join(", ")} ORDER BY ${dims.map((_, i) => i + 1).join(", ")}`;
  return `${sql} LIMIT ${limit}`;
}

