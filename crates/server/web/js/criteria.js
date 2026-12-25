// Criteria builder: rows of (column, operator, value[s]) joined by AND/OR. It writes either
// *IFS criteria strings (">10", "10..20", "North|South", "No*") or a row-predicate formula
// (=AND([@Units]>10, OR([@Region]="North", [@Region]="South"))). Also parses criteria text
// for the grid quick filter chips.

import { isNumericType } from "./api.js";

export const OPS = [
  ["eq", "equals"],
  ["ne", "does not equal"],
  ["gt", "is greater than"],
  ["ge", "is at least"],
  ["lt", "is less than"],
  ["le", "is at most"],
  ["between", "is between"],
  ["in", "is one of"],
  ["contains", "contains"],
  ["starts", "starts with"],
  ["ends", "ends with"],
  ["blank", "is blank"],
  ["notblank", "is not blank"],
];

const NEEDS_VALUE = (op) => !["blank", "notblank"].includes(op);
const isNumText = (s) => s !== "" && Number.isFinite(Number(s));
export const quote = (v) => `"${String(v).replace(/"/g, '""')}"`;
export const rowRef = (name) => (/^[A-Za-z_][A-Za-z0-9_]*$/.test(name) ? `[@${name}]` : `[@[${name}]]`);
export const colRef = (table, name) => `${table}[${name}]`;

/** The *IFS criteria string for one row (without surrounding quotes). */
export function criteriaText(r) {
  const v = String(r.v1 ?? "").trim();
  switch (r.op) {
    case "eq": return v;
    case "ne": return `<>${v}`;
    case "gt": return `>${v}`;
    case "ge": return `>=${v}`;
    case "lt": return `<${v}`;
    case "le": return `<=${v}`;
    case "between": return `${v}..${String(r.v2 ?? "").trim()}`;
    case "in": return v.split(/[,|]/).map((x) => x.trim()).filter(Boolean).join("|");
    case "contains": return `*${v}*`;
    case "starts": return `${v}*`;
    case "ends": return `*${v}`;
    case "blank": return "";
    case "notblank": return "<>";
    default: return v;
  }
}

function lit(v, numeric) {
  const s = String(v).trim();
  return numeric && isNumText(s) ? s : quote(s);
}

/** Row-predicate expression (no leading "=") for one row. */
export function predicateExpr(r, numeric) {
  const ref = rowRef(r.column);
  const v1 = String(r.v1 ?? "").trim();
  const sym = { eq: "=", ne: "<>", gt: ">", ge: ">=", lt: "<", le: "<=" }[r.op];
  if (sym) return `${ref}${sym}${lit(v1, numeric)}`;
  switch (r.op) {
    case "between": return `AND(${ref}>=${lit(v1, numeric)}, ${ref}<=${lit(r.v2 ?? "", numeric)})`;
    case "in": {
      const parts = v1.split(/[,|]/).map((x) => x.trim()).filter(Boolean);
      if (parts.length === 1) return `${ref}=${lit(parts[0], numeric)}`;
      return `OR(${parts.map((p) => `${ref}=${lit(p, numeric)}`).join(", ")})`;
    }
    case "contains": return `ISNUMBER(SEARCH(${quote(v1)}, ${ref}))`;
    case "starts": return `LEFT(${ref}, ${v1.length})=${quote(v1)}`;
    case "ends": return `RIGHT(${ref}, ${v1.length})=${quote(v1)}`;
    case "blank": return `${ref}=""`;
    case "notblank": return `${ref}<>""`;
    default: return "TRUE";
  }
}

/** Combine rows (AND binds tighter than OR) into one predicate formula, or "" when empty. */
export function predicateFormula(rows, columns) {
  const live = rows.filter((r) => r.column && (!NEEDS_VALUE(r.op) || String(r.v1 ?? "").trim() !== ""));
  if (!live.length) return "";
  const num = (name) => isNumericType(columns.find((c) => c.name === name)?.type);
  const groups = [[]];
  live.forEach((r, i) => {
    if (i > 0 && r.join === "or") groups.push([]);
    groups[groups.length - 1].push(predicateExpr(r, num(r.column)));
  });
  const ands = groups.map((g) => (g.length === 1 ? g[0] : `AND(${g.join(", ")})`));
  return `=${ands.length === 1 ? ands[0] : `OR(${ands.join(", ")})`}`;
}

/**
 * Criteria pairs for *IFS functions: `[{column, crit}]`. OR between rows of the same column
 * merges into a "a|b" list; OR across columns cannot be expressed and sets `warning`.
 */
export function criteriaPairs(rows) {
  const live = rows.filter((r) => r.column && (!NEEDS_VALUE(r.op) || String(r.v1 ?? "").trim() !== ""));
  const pairs = [];
  let warning = "";
  live.forEach((r, i) => {
    const text = criteriaText(r);
    if (i > 0 && r.join === "or") {
      const prev = pairs[pairs.length - 1];
      if (prev && prev.column === r.column) {
        prev.crit = `${prev.crit}|${text}`;
        return;
      }
      warning = "OR across different columns can't be written with *IFS functions; use a formula predicate instead.";
    }
    pairs.push({ column: r.column, crit: text });
  });
  return { pairs, warning };
}

/** Plain-English summary of a criteria string, for chips and tooltips. */
export function describeCriteria(text) {
  const t = String(text).trim();
  if (!t) return "is blank";
  if (t.includes("|")) return `is ${t.split("|").join(" or ")}`;
  if (/^-?\d+(\.\d+)?\.\.-?\d+(\.\d+)?$/.test(t)) return `between ${t.replace("..", " and ")}`;
  if (t.includes(",") && t.split(",").every((p) => /^(>=|<=|<>|>|<|=)/.test(p.trim()))) return t.split(",").map((p) => describeCriteria(p.trim())).join(" and ");
  const m = /^(>=|<=|<>|>|<|=)(.*)$/.exec(t);
  if (m) {
    const w = { ">=": "at least", "<=": "at most", "<>": "is not", ">": "greater than", "<": "less than", "=": "is" }[m[1]];
    return m[2] ? `${w} ${m[2]}` : "is not blank";
  }
  if (t.includes("*") || t.includes("?")) return `matches ${t}`;
  return `is ${t}`;
}

// ---------------------------------------------------------------- UI

function mk(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
}

export class CriteriaBuilder {
  /**
   * @param {HTMLElement} host
   * @param {{columns: {name:string,type:string}[], onChange?: () => void, rows?: object[]}} o
   */
  constructor(host, { columns, onChange, rows }) {
    this.host = host;
    this.columns = columns || [];
    this.onChange = onChange || (() => {});
    this.rows = rows || [];
    if (!this.rows.length) this.addRow(false);
    this.render();
  }

  setColumns(columns) {
    this.columns = columns || [];
    for (const r of this.rows) if (!this.columns.some((c) => c.name === r.column)) r.column = this.columns[0]?.name || "";
    this.render();
  }

  addRow(notify = true) {
    this.rows.push({ column: this.columns[0]?.name || "", op: "eq", v1: "", v2: "", join: "and" });
    if (notify) {
      this.render();
      this.onChange();
    }
  }

  render() {
    this.host.textContent = "";
    this.host.classList.add("crit-host");
    this.rows.forEach((r, i) => {
      if (i > 0) {
        const j = mk("select", "select select-sm crit-join");
        j.setAttribute("aria-label", "Combine with previous condition");
        for (const [v, t] of [["and", "AND"], ["or", "OR"]]) j.append(new Option(t, v));
        j.value = r.join || "and";
        j.addEventListener("change", () => { r.join = j.value; this.onChange(); });
        this.host.appendChild(j);
      }
      const row = mk("div", "crit-row");
      const col = mk("select", "select select-sm crit-col");
      col.setAttribute("aria-label", "Column");
      for (const c of this.columns) col.append(new Option(c.name, c.name));
      col.value = r.column;
      col.addEventListener("change", () => { r.column = col.value; this.onChange(); });
      const op = mk("select", "select select-sm crit-op");
      op.setAttribute("aria-label", "Operator");
      for (const [v, t] of OPS) op.append(new Option(t, v));
      op.value = r.op;
      op.addEventListener("change", () => { r.op = op.value; this.render(); this.onChange(); });
      row.append(col, op);
      if (NEEDS_VALUE(r.op)) {
        const v1 = mk("input", "input input-sm crit-val");
        v1.type = "text";
        v1.value = r.v1 || "";
        v1.placeholder = r.op === "in" ? "North, South" : r.op === "between" ? "from" : "value";
        v1.setAttribute("aria-label", "Value");
        v1.addEventListener("input", () => { r.v1 = v1.value; this.onChange(); });
        row.appendChild(v1);
        if (r.op === "between") {
          const v2 = mk("input", "input input-sm crit-val");
          v2.type = "text";
          v2.value = r.v2 || "";
          v2.placeholder = "to";
          v2.setAttribute("aria-label", "Upper value");
          v2.addEventListener("input", () => { r.v2 = v2.value; this.onChange(); });
          row.appendChild(v2);
        }
      }
      const rm = mk("button", "btn btn-ghost btn-sm crit-rm", "×");
      rm.type = "button";
      rm.title = "Remove condition";
      rm.setAttribute("aria-label", "Remove condition");
      rm.addEventListener("click", () => {
        this.rows.splice(i, 1);
        if (!this.rows.length) this.addRow(false);
        this.render();
        this.onChange();
      });
      row.appendChild(rm);
      this.host.appendChild(row);
    });
    const add = mk("button", "btn btn-ghost btn-sm crit-add", "+ Add condition");
    add.type = "button";
    add.addEventListener("click", () => this.addRow());
    this.host.appendChild(add);
  }
}
