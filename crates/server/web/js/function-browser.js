// Function browser (fx / Cmd+Shift+F): searchable catalog from GET /api/formulas, the
// "Describe what you want" box (formula_from_intent) and the guided formula builder.

import { apiFetch, debounce, isNumericType, toast } from "./api.js";
import { CriteriaBuilder, criteriaPairs, colRef, quote } from "./criteria.js";
import { highlightInto } from "./formula-editor.js";
import { formatDisplayNumber } from "./format.js";

let catalogPromise = null;

/** Cached `GET /api/formulas` (the single source of truth for every function). */
export function fetchCatalog(force = false) {
  if (!catalogPromise || force) {
    catalogPromise = apiFetch("/api/formulas").catch((e) => {
      catalogPromise = null;
      throw e;
    });
  }
  return catalogPromise;
}

function mk(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
}

function fmt(v) {
  if (typeof v === "number") return formatDisplayNumber(v);
  if (v === null || v === undefined) return "null";
  return String(v);
}

/** Short text for a preview object `{ok, value, rows, error}`. */
export function previewText(p) {
  if (!p) return "";
  if (p.error) return p.error;
  if (p.value !== null && p.value !== undefined) return fmt(p.value);
  if (p.rows?.length) return `${p.rows.slice(0, 4).map((r) => fmt(r[0])).join(", ")}${p.rows.length > 3 ? ", …" : ""}`;
  return "";
}

/** Cards for 1-3 candidate formulas with explanation, live preview and a "Use" button. */
export function renderCandidates(host, candidates, onUse, { emptyText } = {}) {
  host.textContent = "";
  if (!candidates.length) {
    host.appendChild(mk("p", "fb-empty", emptyText || "No formula matched. Try naming a function and a column, for example \"average money amount where region is north\"."));
    return;
  }
  candidates.forEach((c, i) => {
    const card = mk("div", "fb-cand");
    card.dataset.formula = c.formula;
    const code = mk("code", "fb-cand-formula");
    highlightInto(code, c.formula);
    const exp = mk("div", "fb-cand-exp", c.explanation || "");
    const row = mk("div", "fb-cand-foot");
    const ok = !c.preview || c.preview.ok !== false;
    const prev = mk("span", `fb-cand-prev ${ok ? "ok" : "err"}`, ok ? `= ${previewText(c.preview)}` : c.preview.error || "Does not evaluate");
    const use = mk("button", "btn btn-primary btn-sm fb-use", i === 0 ? "Use this formula" : "Use");
    use.type = "button";
    use.addEventListener("click", () => onUse(c.formula));
    row.append(prev, use);
    card.append(code, exp, row);
    host.appendChild(card);
  });
}

export async function fetchIntent(table, text) {
  const res = await apiFetch("/api/formula/intent", { method: "POST", body: JSON.stringify({ table: table || undefined, text }) });
  return res.candidates || [];
}

// ---------------------------------------------------------------- builder helpers

const isCritRange = (a) => /^criteria_range\d*$/.test(a.name);
const isCrit = (a) => /^criteria\d*$/.test(a.name);

/** Pure: build the formula text from a function doc and the slot values. */
export function buildFormula(doc, slots, pairs) {
  const out = [];
  let emittedPairs = false;
  for (const a of doc.args) {
    if (a.name === "…") continue;
    if (isCritRange(a) || isCrit(a)) {
      if (!emittedPairs) {
        for (const p of pairs) out.push(p.range, quote(p.crit));
        emittedPairs = true;
      }
      continue;
    }
    out.push(slots[a.name] || "");
  }
  while (out.length && out[out.length - 1] === "") out.pop();
  return `=${doc.name}(${out.join(", ")})`;
}

// ---------------------------------------------------------------- dialog

/**
 * @param {{getTable: () => (string|null), getColumns: () => {name:string,type:string}[],
 *   onInsert: (formula: string) => void, tab?: "browse"|"describe"|"build", query?: string}} o
 */
export async function openFunctionBrowser(o) {
  document.querySelector("dialog.fb-dialog")?.close();
  const dlg = mk("dialog", "modal-dialog fb-dialog");
  dlg.setAttribute("aria-label", "Functions");
  dlg.innerHTML = `
    <div class="modal-header">
      <h2>Functions &amp; formulas</h2>
      <button type="button" class="btn btn-ghost btn-sm" data-act="close" aria-label="Close" title="Close">✕</button>
    </div>
    <div class="fb-tabs" role="tablist">
      <button type="button" role="tab" class="fb-tab" data-tab="browse">Browse functions</button>
      <button type="button" role="tab" class="fb-tab" data-tab="describe">Describe what you want</button>
      <button type="button" role="tab" class="fb-tab" data-tab="build">Formula builder</button>
    </div>
    <div class="fb-panels"></div>`;
  const panels = dlg.querySelector(".fb-panels");
  document.body.appendChild(dlg);
  dlg.addEventListener("close", () => dlg.remove());
  dlg.addEventListener("click", (ev) => {
    if (ev.target === dlg || ev.target.closest("[data-act=close]")) dlg.close();
  });
  const insert = (formula) => {
    dlg.close();
    o.onInsert(formula);
  };

  let catalog = [];
  try {
    catalog = await fetchCatalog();
  } catch (err) {
    toast(`Could not load functions: ${err.message}`, "error");
  }
  const byName = new Map(catalog.map((d) => [d.name.toUpperCase(), d]));
  // catalog examples are written against a fixture table; point them at the table in use
  const adapt = (f) => (o.getTable() ? f.replace(/\bTable1\b/g, o.getTable()) : f);
  const panelEls = {};
  const built = {};
  const builders = { browse: buildBrowse, describe: buildDescribe, build: buildBuilder };
  let builderApi = null;

  function show(tab) {
    dlg.querySelectorAll(".fb-tab").forEach((b) => {
      const on = b.dataset.tab === tab;
      b.classList.toggle("active", on);
      b.setAttribute("aria-selected", on ? "true" : "false");
    });
    for (const k of Object.keys(builders)) {
      if (!panelEls[k]) {
        panelEls[k] = mk("div", `fb-panel fb-panel-${k}`);
        panels.appendChild(panelEls[k]);
      }
      panelEls[k].hidden = k !== tab;
    }
    if (!built[tab]) {
      built[tab] = true;
      builders[tab](panelEls[tab]);
    }
    panelEls[tab].querySelector("input:not([type=checkbox]), textarea, select")?.focus();
  }
  dlg.querySelectorAll(".fb-tab").forEach((b) => b.addEventListener("click", () => show(b.dataset.tab)));

  // ---- browse
  function buildBrowse(host) {
    host.innerHTML = `
      <div class="fb-search"><input type="search" class="input fb-search-input" placeholder="Search ${catalog.length} functions: name, category or what it does" aria-label="Search functions" autocomplete="off" spellcheck="false"></div>
      <div class="fb-browse">
        <ul class="fb-cats" aria-label="Categories"></ul>
        <div class="fb-results" role="listbox" aria-label="Functions"></div>
      </div>`;
    const input = host.querySelector(".fb-search-input");
    const catsEl = host.querySelector(".fb-cats");
    const results = host.querySelector(".fb-results");
    const cats = [...new Set(catalog.map((d) => d.category))].sort();
    let cat = "All";
    let selected = 0;
    let shown = [];

    const drawCats = () => {
      catsEl.textContent = "";
      for (const c of ["All", ...cats]) {
        const li = mk("li");
        const b = mk("button", `fb-cat${c === cat ? " active" : ""}`);
        b.type = "button";
        const n = c === "All" ? catalog.length : catalog.filter((d) => d.category === c).length;
        b.append(mk("span", "", c), mk("span", "fb-cat-n", String(n)));
        b.addEventListener("click", () => { cat = c; draw(); drawCats(); });
        li.appendChild(b);
        catsEl.appendChild(li);
      }
    };

    const score = (d, q) => {
      if (!q) return 1;
      const n = d.name.toLowerCase();
      if (n === q) return 100;
      if (n.startsWith(q)) return 80 - n.length / 100;
      if (n.includes(q)) return 60;
      if ((d.aliases || []).some((a) => a.toLowerCase().includes(q))) return 55;
      const hay = `${d.category} ${d.description}`.toLowerCase();
      return q.split(/\s+/).every((w) => hay.includes(w)) ? 30 : 0;
    };

    function draw() {
      const q = input.value.trim().toLowerCase();
      shown = catalog
        .filter((d) => cat === "All" || d.category === cat)
        .map((d) => [d, score(d, q)])
        .filter((x) => x[1] > 0)
        .sort((a, b) => b[1] - a[1] || a[0].name.localeCompare(b[0].name))
        .map((x) => x[0]);
      selected = Math.min(selected, Math.max(0, shown.length - 1));
      results.textContent = "";
      if (!shown.length) results.appendChild(mk("p", "fb-empty", "No functions match. Try a different word."));
      shown.slice(0, 150).forEach((d, i) => results.appendChild(fnCard(d, i)));
      results.querySelector(".fb-fn.sel")?.scrollIntoView({ block: "nearest" });
    }

    function fnCard(d, i) {
      const card = mk("div", `fb-fn${i === selected ? " sel" : ""}`);
      card.setAttribute("role", "option");
      card.setAttribute("aria-selected", i === selected ? "true" : "false");
      card.dataset.name = d.name;
      const head = mk("div", "fb-fn-head");
      head.append(mk("span", "fb-fn-name", d.name), mk("span", "fb-fn-cat", d.category));
      if (d.grain && d.grain !== "scalar") head.appendChild(mk("span", "fb-fn-grain", d.grain));
      const sig = mk("code", "fb-fn-sig", d.signature);
      const desc = mk("div", "fb-fn-desc", d.description);
      card.append(head, sig, desc);
      card.addEventListener("click", () => {
        selected = i;
        draw();
      });
      if (i === selected) {
        if (d.aliases?.length) card.appendChild(mk("div", "fb-fn-alias", `Also: ${d.aliases.join(", ")}`));
        if (d.args?.length) {
          const dl = mk("dl", "fb-args");
          for (const a of d.args) {
            if (a.name === "…") continue;
            const dt = mk("dt", "", `${a.name}${a.optional ? " (optional)" : ""}`);
            dt.appendChild(mk("span", "fb-arg-type", a.type));
            dl.append(dt, mk("dd", "", a.description || ""));
          }
          card.appendChild(dl);
        }
        const exs = mk("div", "fb-examples");
        for (const ex of d.examples || []) {
          const row = mk("div", "fb-ex");
          const code = mk("code", "fb-ex-code");
          highlightInto(code, adapt(ex.formula));
          const btn = mk("button", "btn btn-secondary btn-sm fb-insert", "Insert");
          btn.type = "button";
          btn.addEventListener("click", (ev) => { ev.stopPropagation(); insert(adapt(ex.formula)); });
          row.append(code, btn);
          if (ex.note) row.appendChild(mk("div", "fb-ex-note", ex.note));
          exs.appendChild(row);
        }
        card.appendChild(exs);
        const b = mk("button", "btn btn-ghost btn-sm fb-to-builder", "Open in formula builder");
        b.type = "button";
        b.addEventListener("click", (ev) => { ev.stopPropagation(); show("build"); builderApi?.pick(d.name); });
        card.appendChild(b);
      }
      return card;
    }

    input.addEventListener("input", () => { selected = 0; draw(); });
    input.addEventListener("keydown", (ev) => {
      if (ev.key === "ArrowDown" || ev.key === "ArrowUp") {
        ev.preventDefault();
        if (!shown.length) return;
        selected = (selected + (ev.key === "ArrowDown" ? 1 : -1) + shown.length) % shown.length;
        draw();
      } else if (ev.key === "Enter") {
        ev.preventDefault();
        const d = shown[selected];
        const ex = d?.examples?.[0]?.formula || (d ? `=${d.name}(` : "");
        if (ex) insert(adapt(ex));
      }
    });
    drawCats();
    if (o.query) input.value = o.query;
    draw();
  }

  // ---- describe
  function buildDescribe(host) {
    host.innerHTML = `
      <label class="fb-label" for="fb-intent">Describe what you want</label>
      <div class="fb-intent-row">
        <input id="fb-intent" type="text" class="input fb-intent" placeholder="e.g. median money amount where region is north" autocomplete="off" spellcheck="false">
        <button type="button" class="btn btn-primary" id="fb-intent-go">Suggest formulas</button>
      </div>
      <div class="fb-chips"></div>
      <div class="fb-cands" aria-live="polite"></div>`;
    const input = host.querySelector(".fb-intent");
    const cands = host.querySelector(".fb-cands");
    const chips = host.querySelector(".fb-chips");
    const cols = o.getColumns();
    const num = cols.find((c) => isNumericType(c.type));
    const txt = cols.find((c) => !isNumericType(c.type));
    const examples = [];
    if (num) examples.push(`sum ${num.name.toLowerCase()}`, `average ${num.name.toLowerCase()}`);
    if (num && txt) examples.push(`count ${txt.name.toLowerCase()}`);
    examples.slice(0, 3).forEach((t) => {
      const b = mk("button", "suggest-chip", t);
      b.type = "button";
      b.addEventListener("click", () => { input.value = t; run(); });
      chips.appendChild(b);
    });
    let seq = 0;
    async function run() {
      const text = input.value.trim();
      if (!text) return;
      const s = ++seq;
      cands.textContent = "";
      cands.appendChild(mk("p", "fb-empty", "Thinking…"));
      try {
        const list = await fetchIntent(o.getTable(), text);
        if (s === seq) renderCandidates(cands, list, insert);
      } catch (err) {
        if (s === seq) { cands.textContent = ""; cands.appendChild(mk("p", "fb-empty err", err.message)); }
      }
    }
    host.querySelector("#fb-intent-go").addEventListener("click", run);
    input.addEventListener("keydown", (ev) => {
      if (ev.key === "Enter") { ev.preventDefault(); run(); }
    });
  }

  // ---- builder
  function buildBuilder(host) {
    host.innerHTML = `
      <div class="fb-build">
        <div class="fb-build-form">
          <label class="fb-label" for="fb-fn-pick">Function</label>
          <select id="fb-fn-pick" class="select"></select>
          <div class="fb-fn-blurb"></div>
          <div class="fb-slots"></div>
        </div>
        <div class="fb-build-out">
          <div class="fb-label">Formula</div>
          <code class="fb-build-formula" data-testid="builder-formula"></code>
          <div class="fe-status" hidden></div>
          <div class="fb-build-actions">
            <button type="button" class="btn btn-primary" id="fb-build-insert">Insert into formula bar</button>
          </div>
        </div>
      </div>`;
    const pick = host.querySelector("#fb-fn-pick");
    const blurb = host.querySelector(".fb-fn-blurb");
    const slotsEl = host.querySelector(".fb-slots");
    const out = host.querySelector(".fb-build-formula");
    const status = host.querySelector(".fe-status");
    const cats = [...new Set(catalog.map((d) => d.category))].sort();
    for (const c of cats) {
      const g = document.createElement("optgroup");
      g.label = c;
      for (const d of catalog.filter((x) => x.category === c).sort((a, b) => a.name.localeCompare(b.name))) g.appendChild(new Option(d.name, d.name));
      pick.appendChild(g);
    }
    const table = () => o.getTable();
    const columns = () => o.getColumns();
    let doc = null;
    let slots = {};
    let critBuilder = null;
    let current = "";

    const validate = debounce(async () => {
      if (!current) return;
      status.hidden = false;
      try {
        const r = await apiFetch("/api/formula/validate", { method: "POST", body: JSON.stringify({ table: table() || undefined, formula: current }) });
        status.className = `fe-status ${r.ok ? "ok" : "err"}`;
        status.textContent = r.ok ? `✓ Valid${r.preview ? ` = ${previewText(r.preview)}` : ""}` : `✕ ${r.error}`;
      } catch (e) {
        status.className = "fe-status err";
        status.textContent = `✕ ${e.message}`;
      }
    }, 250);

    const refresh = () => {
      const { pairs, warning } = critBuilder ? criteriaPairs(critBuilder.rows) : { pairs: [], warning: "" };
      const withRange = pairs.map((p) => ({ range: colRef(table() || "Table", p.column), crit: p.crit }));
      current = buildFormula(doc, slots, withRange);
      highlightInto(out, current);
      let w = host.querySelector(".fb-warn");
      if (warning) {
        if (!w) { w = mk("div", "fb-warn"); out.after(w); }
        w.textContent = warning;
      } else w?.remove();
      validate();
    };

    function setDoc(name) {
      doc = byName.get(name.toUpperCase());
      if (!doc) return;
      pick.value = doc.name;
      blurb.textContent = doc.description;
      slots = {};
      critBuilder = null;
      slotsEl.textContent = "";
      const colOpts = columns();
      let critDone = false;
      for (const a of doc.args) {
        if (a.name === "…") continue;
        if (isCritRange(a) || isCrit(a)) {
          if (critDone) continue;
          critDone = true;
          slotsEl.appendChild(mk("div", "fb-label", "Conditions"));
          const host2 = mk("div", "fb-crit");
          slotsEl.appendChild(host2);
          critBuilder = new CriteriaBuilder(host2, { columns: colOpts, onChange: refresh });
          continue;
        }
        const wrap = mk("label", "fb-slot");
        wrap.appendChild(mk("span", "fb-slot-name", `${a.name}${a.optional ? " (optional)" : ""}`));
        if (a.type === "range" && colOpts.length) {
          const s = mk("select", "select");
          s.setAttribute("aria-label", a.name);
          s.appendChild(new Option(a.optional ? "(none)" : "Choose a column…", ""));
          for (const c of colOpts) s.appendChild(new Option(`${c.name}  ·  ${isNumericType(c.type) ? "number" : /DATE|TIME/i.test(c.type) ? "date" : "text"}`, colRef(table() || "Table", c.name)));
          const firstNum = colOpts.find((c) => isNumericType(c.type));
          if (!a.optional && a.name !== "criteria_range" && firstNum && /sum|average|median|max|min|range|values?/i.test(a.name)) s.value = colRef(table() || "Table", firstNum.name);
          slots[a.name] = s.value;
          s.addEventListener("change", () => { slots[a.name] = s.value; refresh(); });
          wrap.appendChild(s);
        } else {
          const i = mk("input", "input");
          i.type = "text";
          i.placeholder = a.description || a.name;
          i.setAttribute("aria-label", a.name);
          i.addEventListener("input", () => { slots[a.name] = i.value; refresh(); });
          wrap.appendChild(i);
        }
        slotsEl.appendChild(wrap);
      }
      refresh();
    }
    pick.addEventListener("change", () => setDoc(pick.value));
    host.querySelector("#fb-build-insert").addEventListener("click", () => insert(current));
    builderApi = { pick: setDoc };
    builderApi.pick(byName.has("SUMIFS") ? "SUMIFS" : catalog[0]?.name || "SUM");
  }

  const tab = o.tab || "browse";
  show(tab);
  dlg.showModal();
  if (tab === "browse") dlg.querySelector(".fb-search-input")?.focus();
  return dlg;
}
