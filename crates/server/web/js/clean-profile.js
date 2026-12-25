// Clean mode: column quality bars, the column profile panel, suggested fixes and the merge dialog.

const fmtInt = (n) => (n == null ? "" : Number(n).toLocaleString());

export function fmtNum(v) {
  if (v == null || v === "") return "";
  const n = Number(v);
  if (!Number.isFinite(n)) return String(v);
  const a = Math.abs(n);
  if (a !== 0 && (a >= 1e9 || a < 1e-3)) return n.toExponential(2);
  return n.toLocaleString(undefined, { maximumFractionDigits: a >= 100 ? 1 : 3 });
}

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}

const KIND_GLYPH = { text: "ABC", number: "123", date: "DATE", boolean: "T/F", other: "?" };

export function typeBadge(col, prof) {
  const k = prof && prof.inferred_type && prof.inferred_type !== "text" && prof.kind === "text" ? prof.inferred_type : col.kind || kindOf(col.type);
  const b = el("span", `cl-type cl-type-${k}`, KIND_GLYPH[k] || "?");
  b.title = prof && prof.kind === "text" && k !== "text" ? `${col.type} (looks like ${k})` : col.type;
  return b;
}

export function kindOf(ty = "") {
  const t = ty.toUpperCase();
  if (t === "VARCHAR") return "text";
  if (t === "DATE" || t.startsWith("TIMESTAMP")) return "date";
  if (t === "BOOLEAN") return "boolean";
  if (/INT|DECIMAL|DOUBLE|FLOAT|REAL/.test(t)) return "number";
  return "other";
}

/** Valid / error / empty bar for one column, with a hover breakdown. `prof` may be null (loading). */
export function qualityBar(prof) {
  const wrap = el("div", "cl-q");
  if (!prof) {
    wrap.classList.add("loading");
    wrap.append(el("div", "cl-q-bar"), el("div", "cl-q-text", " "));
    return wrap;
  }
  const bar = el("div", "cl-q-bar");
  const seg = (cls, pct) => {
    if (pct <= 0) return;
    const s = el("span", `cl-q-seg ${cls}`);
    s.style.width = `${Math.max(pct, 1.5)}%`;
    bar.appendChild(s);
  };
  seg("valid", prof.valid_pct);
  seg("error", prof.error_pct);
  seg("empty", prof.empty_pct);
  const txt = el("div", "cl-q-text");
  const parts = [`${trimPct(prof.valid_pct)}% valid`];
  if (prof.error_pct > 0) parts.push(`${trimPct(prof.error_pct)}% error`);
  if (prof.empty_pct > 0) parts.push(`${trimPct(prof.empty_pct)}% empty`);
  txt.textContent = parts.join(" · ");
  wrap.title = [
    `${fmtInt(prof.valid)} valid (${trimPct(prof.valid_pct)}%)`,
    `${fmtInt(prof.errors)} error (${trimPct(prof.error_pct)}%)` + (prof.error_examples?.length ? `: ${prof.error_examples.slice(0, 3).join(", ")}` : ""),
    `${fmtInt(prof.empty)} empty (${trimPct(prof.empty_pct)}%)`,
    `${fmtInt(prof.distinct)} distinct`,
  ].join("\n");
  const flagged = (prof.issues || []).filter((i) => i.kind !== "blanks" && i.kind !== "constant");
  if (flagged.length) {
    const dot = el("span", "cl-q-issues", String(flagged.length));
    dot.title = flagged.map((i) => ISSUE_LABEL[i.kind] || i.kind).join(", ");
    txt.appendChild(dot);
  }
  wrap.append(bar, txt);
  return wrap;
}

const trimPct = (p) => (Number.isInteger(p) ? String(p) : p.toFixed(1));

export const ISSUE_LABEL = {
  blanks: "Blank values",
  whitespace: "Stray whitespace",
  mixed_case: "Inconsistent capitalisation",
  near_duplicates: "Near-duplicate categories",
  dates_as_text: "Dates stored as text",
  numbers_as_text: "Numbers stored as text",
  booleans_as_text: "True/false stored as text",
  errors: "Values that fail the detected type",
  outliers: "Outliers",
  constant: "Constant column",
};

// ---------------------------------------------------------------- column profile panel

function histogramSvg(h) {
  const W = 360;
  const H = 70;
  const max = Math.max(...h.counts, 1);
  const bw = W / h.counts.length;
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", `0 0 ${W} ${H}`);
  svg.setAttribute("class", "cl-hist");
  svg.setAttribute("role", "img");
  svg.setAttribute("preserveAspectRatio", "none");
  h.counts.forEach((c, i) => {
    const r = document.createElementNS(ns, "rect");
    const bh = c ? Math.max((c / max) * (H - 4), 2) : 0;
    r.setAttribute("x", String(i * bw + 1));
    r.setAttribute("width", String(Math.max(bw - 2, 1)));
    r.setAttribute("y", String(H - bh));
    r.setAttribute("height", String(bh));
    r.setAttribute("rx", "2");
    const t = document.createElementNS(ns, "title");
    const lo = h.min + i * h.width;
    t.textContent = `${edge(h, lo)} to ${edge(h, lo + h.width)}: ${fmtInt(c)} rows`;
    r.appendChild(t);
    svg.appendChild(r);
  });
  return svg;
}

function edge(h, v) {
  if (h.kind === "date") return new Date(v * 1000).toISOString().slice(0, 10);
  return fmtNum(v);
}

/** Profile panel. `prof` is the (detailed) profile of one column, or null while loading. */
export function renderProfilePanel(root, colName, prof, { onFix } = {}) {
  root.replaceChildren();
  if (!colName) {
    root.appendChild(el("div", "cl-empty", "Click a column header to see its profile."));
    return;
  }
  const head = el("div", "cl-prof-head");
  head.append(el("strong", "", colName));
  if (!prof) {
    head.append(el("span", "muted", "profiling..."));
    root.appendChild(head);
    return;
  }
  const pill = el("span", "pill", prof.kind === "text" && prof.inferred_type !== "text" ? `${prof.type} (looks like ${prof.inferred_type})` : prof.type);
  head.append(pill);
  root.appendChild(head);

  const body = el("div", "cl-prof-body");
  // statistics
  const stats = el("dl", "cl-stats");
  const add = (k, v) => {
    if (v == null || v === "") return;
    stats.append(el("dt", "", k), el("dd", "", v));
  };
  add("Rows", fmtInt(prof.rows));
  add("Empty", `${fmtInt(prof.empty)} (${trimPct(prof.empty_pct)}%)`);
  if (prof.errors) add("Errors", `${fmtInt(prof.errors)} (${trimPct(prof.error_pct)}%)`);
  add("Distinct", fmtInt(prof.distinct));
  const numeric = prof.kind === "number" || prof.inferred_type === "number";
  const isDate = prof.kind === "date" || prof.inferred_type === "date";
  add("Min", numeric ? fmtNum(prof.min) : prof.min);
  add("Max", numeric ? fmtNum(prof.max) : prof.max);
  if (numeric) {
    add("Mean", fmtNum(prof.mean));
    add("Std dev", fmtNum(prof.std));
  }
  if (prof.kind === "text" && !isDate && !numeric) add("Length", prof.min_len != null ? `${prof.min_len} to ${prof.max_len}` : "");
  body.appendChild(stats);

  // distribution
  const dist = el("div", "cl-dist");
  if (prof.histogram) {
    dist.append(el("div", "cl-sub", "Distribution"), histogramSvg(prof.histogram));
    const ax = el("div", "cl-axis");
    ax.append(el("span", "", edge(prof.histogram, prof.histogram.min)), el("span", "", edge(prof.histogram, prof.histogram.max)));
    dist.appendChild(ax);
  }
  if (prof.top_values?.length && !(prof.histogram && prof.distinct > 25)) {
    dist.appendChild(el("div", "cl-sub", prof.distinct > 10 ? "Top values" : "Values"));
    const total = Math.max(prof.rows, 1);
    const list = el("div", "cl-top");
    for (const t of prof.top_values) {
      const row = el("div", "cl-top-row");
      const lbl = el("span", "cl-top-label", t.value === "" ? "(blank)" : t.value);
      lbl.title = t.value;
      const bar = el("span", "cl-top-bar");
      const fill = el("span", "cl-top-fill");
      fill.style.width = `${Math.max((t.count / total) * 100, 1)}%`;
      bar.appendChild(fill);
      row.append(lbl, bar, el("span", "cl-top-n", fmtInt(t.count)));
      list.appendChild(row);
    }
    dist.appendChild(list);
  }
  if (!dist.childNodes.length && prof.top_values === undefined) dist.appendChild(el("div", "cl-empty", "Loading distribution..."));
  else if (!dist.childNodes.length) dist.appendChild(el("div", "cl-empty", prof.distinct > 1000 ? "Mostly unique values: no distribution shown." : "No distribution available."));
  body.appendChild(dist);

  // patterns + issues
  const side = el("div", "cl-side-col");
  if (prof.pattern_examples?.length) {
    side.appendChild(el("div", "cl-sub", "Patterns"));
    for (const p of prof.pattern_examples.slice(0, 4)) {
      const r = el("div", "cl-pat");
      r.append(el("code", "", p.pattern), el("span", "muted", `e.g. ${p.example}`), el("span", "cl-top-n", fmtInt(p.count)));
      side.appendChild(r);
    }
  }
  side.appendChild(el("div", "cl-sub", "Detected issues"));
  const issues = prof.issues || [];
  if (!issues.length) side.appendChild(el("div", "cl-ok", "No issues found."));
  for (const i of issues) {
    const r = el("div", "cl-issue");
    r.append(el("span", "cl-issue-n", fmtInt(i.count)), el("span", "", ISSUE_LABEL[i.kind] || i.kind));
    if (i.kind === "dates_as_text" && i.detail?.display) r.append(el("span", "pill", i.detail.display));
    side.appendChild(r);
  }
  if (prof.error_examples?.length) {
    const ex = el("div", "cl-err-ex");
    ex.append(el("span", "muted", "Failing values: "), document.createTextNode(prof.error_examples.slice(0, 5).map((e) => `"${e}"`).join(", ")));
    side.appendChild(ex);
  }
  body.appendChild(side);
  root.appendChild(body);
}

// ---------------------------------------------------------------- suggested fixes

const KIND_ICON = {
  empty_rows: "Rows",
  duplicates: "Dupes",
  whitespace: "Space",
  dates_as_text: "Date",
  numbers_as_text: "123",
  booleans_as_text: "T/F",
  mixed_case: "Aa",
  near_duplicates: "≈",
  outliers: "Out",
  blanks: "Blank",
};

export function renderSuggestions(root, list, { loading, onApply, onReview, onApplyAll }) {
  root.replaceChildren();
  if (loading) {
    root.appendChild(el("div", "cl-empty", "Looking for problems..."));
    return;
  }
  if (!list.length) {
    const ok = el("div", "cl-empty cl-ok-big");
    ok.append(el("strong", "", "Looks clean"), el("span", "muted", "No whitespace, type, duplicate, blank or outlier problems detected."));
    root.appendChild(ok);
    return;
  }
  const bar = el("div", "cl-sugg-bar");
  bar.append(el("span", "muted", `${list.length} suggested fix${list.length === 1 ? "" : "es"}`));
  const all = el("button", "btn btn-ghost btn-sm", "Apply all safe fixes");
  all.type = "button";
  all.id = "clean-apply-all";
  all.title = "Apply every fix that does not remove rows";
  all.addEventListener("click", () => onApplyAll());
  bar.appendChild(all);
  root.appendChild(bar);
  for (const s of list) {
    const card = el("div", `cl-sugg sev-${s.severity}`);
    card.dataset.kind = s.kind;
    card.dataset.sid = s.id;
    const ic = el("span", `cl-sugg-ic k-${s.kind}`, KIND_ICON[s.kind] || "Fix");
    const mid = el("div", "cl-sugg-mid");
    mid.append(el("div", "cl-sugg-reason", s.reason));
    const meta = el("div", "cl-sugg-meta");
    meta.append(el("span", "cl-impact", `${fmtInt(s.impact_rows)} row${s.impact_rows === 1 ? "" : "s"}`));
    mid.appendChild(meta);
    const act = el("div", "cl-sugg-act");
    const apply = el("button", "btn btn-primary btn-sm", "Apply");
    apply.type = "button";
    apply.dataset.act = "apply";
    apply.addEventListener("click", () => onApply(s));
    const review = el("button", "btn btn-ghost btn-sm", s.kind === "near_duplicates" || s.kind === "mixed_case" ? "Review" : "Edit");
    review.type = "button";
    review.dataset.act = "review";
    review.addEventListener("click", () => onReview(s));
    act.append(apply, review);
    card.append(ic, mid, act);
    root.appendChild(card);
  }
}

/** Steps that never remove rows are safe to apply in bulk. */
export function isSafeSuggestion(s) {
  return !["empty_rows", "duplicates", "blanks"].includes(s.kind);
}

// ---------------------------------------------------------------- merge dialog

/** Review fuzzy clusters: choose which groups to merge and what each becomes. */
export function openMergeDialog({ column, clusters, onApply }) {
  const dlg = document.createElement("dialog");
  dlg.className = "modal-dialog cl-dialog cl-merge";
  dlg.setAttribute("aria-label", `Merge similar values in ${column}`);
  const head = el("div", "modal-header");
  head.append(el("h2", "", `Merge similar values in ${column}`));
  const x = el("button", "btn btn-ghost btn-sm", "✕");
  x.type = "button";
  x.setAttribute("aria-label", "Close");
  head.appendChild(x);
  const body = el("div", "modal-body cl-merge-body");
  const state = clusters.map((c) => ({ on: true, canonical: c.canonical, c }));
  if (!clusters.length) body.appendChild(el("div", "cl-empty", "No near-duplicate values found in this column."));
  const foot = el("div", "modal-footer");
  const cancel = el("button", "btn btn-secondary", "Cancel");
  cancel.type = "button";
  const ok = el("button", "btn btn-primary", "Merge");
  ok.type = "button";
  ok.dataset.act = "merge-ok";
  const summary = el("span", "muted cl-merge-sum");
  foot.append(summary, cancel, ok);
  const upd = () => {
    const rows = state.filter((s) => s.on).reduce((a, s) => a + s.c.members.filter((m) => m.value !== s.canonical).reduce((x, m) => x + m.count, 0), 0);
    summary.textContent = `${fmtInt(rows)} row${rows === 1 ? "" : "s"} will change`;
    ok.disabled = !state.some((s) => s.on);
  };
  state.forEach((s, ci) => {
    const card = el("div", "cl-cluster");
    const top = el("label", "cl-cluster-top");
    const cb = document.createElement("input");
    cb.type = "checkbox";
    cb.checked = true;
    cb.addEventListener("change", () => {
      s.on = cb.checked;
      card.classList.toggle("off", !s.on);
      upd();
    });
    top.append(cb, el("span", "cl-cluster-kind", s.c.kind === "case" ? "Capitalisation" : "Similar spelling"));
    card.appendChild(top);
    const chips = el("div", "cl-chips");
    for (const m of s.c.members) {
      const chip = el("button", `cl-chip${m.value === s.canonical ? " canon" : ""}`);
      chip.type = "button";
      chip.title = "Use this value for the whole group";
      chip.append(el("span", "", m.value), el("small", "", fmtInt(m.count)));
      chip.addEventListener("click", () => {
        s.canonical = m.value;
        input.value = m.value;
        chips.querySelectorAll(".cl-chip").forEach((c) => c.classList.toggle("canon", c === chip));
        upd();
      });
      chips.appendChild(chip);
    }
    card.appendChild(chips);
    const row = el("div", "cl-cluster-to");
    row.append(el("span", "muted", "Becomes"));
    const input = document.createElement("input");
    input.className = "input input-sm";
    input.value = s.canonical;
    input.setAttribute("aria-label", `Replacement for group ${ci + 1}`);
    input.addEventListener("input", () => {
      s.canonical = input.value;
      chips.querySelectorAll(".cl-chip").forEach((c) => c.classList.toggle("canon", c.firstChild.textContent === input.value));
      upd();
    });
    row.appendChild(input);
    card.appendChild(row);
    body.appendChild(card);
  });
  upd();
  dlg.append(head, body, foot);
  document.body.appendChild(dlg);
  const close = () => dlg.close();
  x.addEventListener("click", close);
  cancel.addEventListener("click", close);
  ok.addEventListener("click", () => {
    const mapping = {};
    for (const s of state) {
      if (!s.on) continue;
      for (const m of s.c.members) if (m.value !== s.canonical) mapping[m.value] = s.canonical;
    }
    close();
    onApply(mapping);
  });
  dlg.addEventListener("close", () => dlg.remove());
  dlg.showModal();
}
