// Formula editor: syntax-coloured overlay, autocomplete, Excel-style signature tooltip,
// auto-closing brackets/quotes and debounced live validation with a result preview.
// Wraps a plain <input>; no editor library. Completion/validation come from the server
// (/api/formula/complete, /api/formula/validate) so the engine stays the single source of truth.

import { apiFetch, debounce } from "./api.js";
import { formatDisplayNumber } from "./format.js";
import { fetchCatalog } from "./function-browser.js";

// ---------------------------------------------------------------- syntax colouring

const TOKEN_RE = new RegExp(
  [
    '(?<str>"(?:[^"]|"")*"?)',
    "(?<ref>\\[@?\\[[^\\]]*\\]?\\]?|\\[[^\\]]*\\]?)",
    "(?<tbl>[\\p{L}_][\\p{L}\\p{N}_.]*(?=\\[))",
    "(?<fn>[\\p{L}_][\\p{L}\\p{N}_.]*(?=\\s*\\())",
    "(?<num>\\d+(?:\\.\\d+)?(?:[eE][+-]?\\d+)?)",
    "(?<op><>|>=|<=|[-+*/^&=<>:%,;])",
    "(?<par>[()])",
    "(?<id>[\\p{L}_][\\p{L}\\p{N}_.]*)",
    "(?<ws>\\s+)",
  ].join("|"),
  "uy"
);

const CLASS_OF = { str: "tk-str", ref: "tk-ref", tbl: "tk-ref", fn: "tk-fn", num: "tk-num", op: "tk-op", par: "tk-par", id: "tk-id" };

/** Split formula text into `[{text, cls}]` tokens (cls may be ""). Never drops characters. */
export function tokenize(text) {
  const out = [];
  let pos = 0;
  TOKEN_RE.lastIndex = 0;
  while (pos < text.length) {
    TOKEN_RE.lastIndex = pos;
    const m = TOKEN_RE.exec(text);
    if (!m || !m[0]) {
      out.push({ text: text[pos], cls: "" });
      pos += 1;
      continue;
    }
    const kind = Object.keys(m.groups).find((k) => m.groups[k] !== undefined);
    out.push({ text: m[0], cls: CLASS_OF[kind] || "" });
    pos += m[0].length;
  }
  return out;
}

export function highlightInto(el, text) {
  el.textContent = "";
  for (const t of tokenize(text)) {
    if (!t.cls) {
      el.appendChild(document.createTextNode(t.text));
    } else {
      const s = document.createElement("span");
      s.className = t.cls;
      s.textContent = t.text;
      el.appendChild(s);
    }
  }
}

// ---------------------------------------------------------------- cursor context

const isWord = (c) => !!c && /[\p{L}\p{N}_.]/u.test(c);

/** Where the cursor is: inside a string, inside `[...]`, on an identifier prefix, or nowhere. */
export function contextAt(text, cursor) {
  const before = text.slice(0, cursor);
  let inStr = false;
  let strStart = -1;
  let bracket = -1;
  for (let i = 0; i < before.length; i++) {
    const ch = before[i];
    if (inStr) {
      if (ch === '"') {
        if (before[i + 1] === '"') i++;
        else inStr = false;
      }
    } else if (bracket >= 0) {
      if (ch === "]") bracket = -1;
    } else if (ch === '"') {
      inStr = true;
      strStart = i;
    } else if (ch === "[") {
      bracket = i;
    }
  }
  if (inStr) {
    // replace through the closing quote when the cursor sits right before it
    let end = cursor;
    if (text[end] === '"') end += 1;
    return { kind: "string", start: strStart, end, prefix: before.slice(strStart + 1) };
  }
  if (bracket >= 0) {
    let s = bracket + 1;
    while (before[s] === "@" || before[s] === "[") s++;
    return { kind: "bracket", start: s, end: cursor, prefix: before.slice(s) };
  }
  let s = cursor;
  while (s > 0 && isWord(before[s - 1])) s--;
  let e = cursor;
  while (e < text.length && isWord(text[e])) e++;
  const prefix = before.slice(s);
  return { kind: "ident", start: s, end: e, prefix };
}

/** Should a completion list open here? (Never after `)` or a number: Enter must run the formula.) */
function wantsList(text, cursor, ctx) {
  if (ctx.kind === "string" || ctx.kind === "bracket") return true;
  if (ctx.prefix) return !/^\d/.test(ctx.prefix);
  let i = cursor - 1;
  while (i >= 0 && text[i] === " ") i--;
  return i < 0 || "(,[=+-*/^&<>;".includes(text[i]);
}

// ---------------------------------------------------------------- signature rendering

/**
 * Which signature part is active. Arguments marked repeating (`name…`) cycle as a group, so in
 * `SUMIFS(value_range, criteria_range…, criteria…)` the 4th argument is `criteria_range` again.
 */
export function activePart(parts, active) {
  const names = parts.map((p) => p.trim());
  const real = names.filter((p) => p !== "…");
  if (active < real.length) return Math.max(0, active);
  const tail = names.map((p, i) => (p.endsWith("…") && p !== "…" ? i : -1)).filter((i) => i >= 0);
  if (tail.length) return tail[(active - tail[0]) % tail.length];
  return Math.max(0, real.length - 1);
}

/** Render `NAME(a, b, [c, d], …)` with the active argument in bold. */
export function renderSignature(el, sig) {
  el.textContent = "";
  const text = sig.signature || "";
  const open = text.indexOf("(");
  if (open < 0) {
    el.textContent = text;
    return;
  }
  const head = document.createElement("span");
  head.className = "fe-sig-name";
  head.textContent = text.slice(0, open + 1);
  el.appendChild(head);
  const inner = text.slice(open + 1, text.lastIndexOf(")") >= 0 ? text.lastIndexOf(")") : text.length);
  const parts = inner.split(",");
  const idx = activePart(parts, sig.active_arg || 0);
  parts.forEach((p, i) => {
    if (i > 0) el.appendChild(document.createTextNode(","));
    const s = document.createElement("span");
    s.className = i === idx && p.trim() !== "…" ? "fe-arg fe-arg-active" : "fe-arg";
    s.textContent = p;
    s.dataset.arg = String(i);
    el.appendChild(s);
  });
  el.appendChild(document.createTextNode(")"));
}

let catalogByName = null;
fetchCatalog().then((c) => (catalogByName = new Map(c.map((d) => [d.name.toUpperCase(), d]))), () => {});

/** Active argument's doc; repeating groups cycle (criteria_range, criteria, criteria_range, …). */
function argDocFor(sig) {
  const doc = catalogByName?.get(String(sig.name || "").toUpperCase());
  if (!doc?.args?.length) return sig.arg_doc;
  const parts = (sig.signature || "").slice((sig.signature || "").indexOf("(") + 1).replace(/\)$/, "").split(",");
  const i = activePart(parts, sig.active_arg || 0);
  const name = (parts[i] || "").trim().replace(/[\[\]…]/g, "");
  return doc.args.find((a) => a.name === name) || sig.arg_doc;
}

const KIND_BADGE = { function: "fx", column: "col", table: "tbl", criteria: "?", keyword: "kw" };

function typeBadge(detail) {
  const d = String(detail || "");
  if (d === "datetime") return "date";
  if (d === "bool") return "yes/no";
  return ["number", "text", "date"].includes(d) ? d : "";
}

const RANK_PREFIX = { function: 0, table: 1, column: 2, keyword: 3, criteria: 4 };
const RANK_EMPTY = { column: 0, criteria: 1, table: 2, function: 3, keyword: 4 };

/** Narrow the server's candidates to what fits the cursor (kind, typed prefix) and order them. */
export function refine(items, ctx, text) {
  const p = (ctx.prefix || "").replace(/^"/, "").toLowerCase();
  let out = items;
  if (ctx.kind === "string") out = out.filter((i) => i.kind === "criteria" && i.label.replace(/^"/, "").toLowerCase().startsWith(p));
  else if (ctx.kind === "bracket") out = out.filter((i) => i.kind === "column" && i.label.toLowerCase().includes(p));
  else if (p) out = out.filter((i) => i.kind !== "criteria" && i.label.toLowerCase().startsWith(p));
  else {
    const before = text.slice(0, ctx.start).trimEnd();
    const atStart = before === "" || before === "=" || /[=+\-*/^&<>]$/.test(before);
    out = out.filter((i) => atStart || i.kind !== "function");
  }
  const rank = p ? RANK_PREFIX : RANK_EMPTY;
  return out.map((i, n) => [i, n]).sort((a, b) => (rank[a[0].kind] ?? 9) - (rank[b[0].kind] ?? 9) || a[1] - b[1]).map((x) => x[0]);
}

let UID = 0;

// ---------------------------------------------------------------- the editor

export class FormulaEditor {
  /**
   * @param {HTMLInputElement} input
   * @param {{getTable?: () => (string|null), statusEl?: HTMLElement, onChange?: (v:string)=>void,
   *   validate?: boolean, proseHint?: boolean}} opts
   */
  constructor(input, opts = {}) {
    this.input = input;
    this.opts = { validate: true, proseHint: true, ...opts };
    this.id = ++UID;
    this.items = [];
    this.index = 0;
    this.signature = null;
    this.seq = 0;
    this.vseq = 0;
    this.ctx = null;
    this._build();
    this._bind();
    this._paint();
  }

  get value() {
    return this.input.value;
  }

  get table() {
    return this.opts.getTable ? this.opts.getTable() : null;
  }

  setValue(v, { validate = true } = {}) {
    this.input.value = v;
    this._paint();
    this._closePop();
    if (validate) this._validateSoon();
    if (this.opts.onChange) this.opts.onChange(v);
  }

  focus() {
    this.input.focus();
  }

  /** Insert text at the caret (used by the function browser / pickers). */
  insertAtCursor(text) {
    const i = this.input;
    const s = i.selectionStart ?? i.value.length;
    const e = i.selectionEnd ?? s;
    i.setRangeText(text, s, e, "end");
    this._afterEdit();
  }

  destroy() {
    this._closePop();
    this.pop?.remove();
    delete this.input.value;
    this.wrap.replaceWith(this.input);
    this.input.classList.remove("fe-input");
  }

  // ------------------------------------------------------------ DOM

  _build() {
    const input = this.input;
    this.wrap = document.createElement("div");
    this.wrap.className = "fe-wrap";
    input.parentNode.insertBefore(this.wrap, input);
    this.hl = document.createElement("div");
    this.hl.className = "fe-hl";
    this.hl.setAttribute("aria-hidden", "true");
    this.hlInner = document.createElement("span");
    this.hl.appendChild(this.hlInner);
    this.state = document.createElement("span");
    this.state.className = "fe-state";
    this.state.setAttribute("aria-hidden", "true");
    this.wrap.append(this.hl, input, this.state);
    input.classList.add("fe-input");
    input.setAttribute("role", "combobox");
    input.setAttribute("aria-autocomplete", "list");
    input.setAttribute("aria-expanded", "false");
    input.setAttribute("autocomplete", "off");
    input.setAttribute("spellcheck", "false");

    this.pop = document.createElement("div");
    this.pop.className = "fe-pop";
    this.pop.hidden = true;
    this.pop.addEventListener("mousedown", (ev) => ev.preventDefault());
    this.tip = document.createElement("div");
    this.tip.className = "fe-tip";
    this.tipSig = document.createElement("div");
    this.tipSig.className = "fe-tip-sig";
    this.tipDoc = document.createElement("div");
    this.tipDoc.className = "fe-tip-doc";
    this.tip.append(this.tipSig, this.tipDoc);
    this.list = document.createElement("ul");
    this.list.className = "fe-list";
    this.list.id = `fe-list-${this.id}`;
    this.list.setAttribute("role", "listbox");
    input.setAttribute("aria-controls", this.list.id);
    this.pop.append(this.tip, this.list);
    (input.closest("dialog") || document.body).appendChild(this.pop);
  }

  _bind() {
    const i = this.input;
    // programmatic `input.value = ...` (suggestion chips, cell activation) must repaint the overlay
    const desc = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value");
    Object.defineProperty(i, "value", {
      configurable: true,
      get() { return desc.get.call(this); },
      set: (v) => { desc.set.call(i, v); this._paint(); },
    });
    const complete = debounce(() => this._complete(), 40);
    this._completeSoon = complete;
    this._validateSoon = debounce(() => this._validate(), 320);
    i.addEventListener("input", () => this._afterEdit());
    i.addEventListener("keydown", (ev) => this._onKey(ev));
    i.addEventListener("keyup", (ev) => {
      if (["ArrowLeft", "ArrowRight", "Home", "End"].includes(ev.key)) this._moved();
      this._syncScroll();
    });
    i.addEventListener("click", () => this._moved());
    i.addEventListener("focus", () => this._moved());
    i.addEventListener("scroll", () => this._syncScroll());
    i.addEventListener("blur", () => setTimeout(() => this._closePop(), 120));
    i.addEventListener("select", () => this._syncScroll());
    this._onWin = () => this._place();
    window.addEventListener("resize", this._onWin);
    window.addEventListener("scroll", this._onWin, true);
  }

  _paint() {
    highlightInto(this.hlInner, this.input.value);
    this._syncScroll();
  }

  _syncScroll() {
    this.hlInner.style.transform = `translateX(${-this.input.scrollLeft}px)`;
  }

  // ------------------------------------------------------------ editing

  _afterEdit() {
    this._paint();
    if (!this.input.value.trim()) {
      this.vseq++;
      this._setState(null);
      if (this.opts.statusEl) this.opts.statusEl.hidden = true;
    }
    this._refilterLocally();
    if (this.opts.onChange) this.opts.onChange(this.input.value);
    this._completeSoon();
    this._validateSoon();
    requestAnimationFrame(() => this._syncScroll());
  }

  /** Narrow the last server answer to the new text immediately; the fresh answer follows. */
  _refilterLocally() {
    if (this.pop.hidden || !this.rawItems?.length || !this._isFormula()) return;
    const text = this.input.value;
    const cursor = this.input.selectionStart ?? text.length;
    const ctx = contextAt(text, cursor);
    if (ctx.kind !== this.ctx?.kind) {
      // the old answer is for another kind of position: hide it until the fresh one arrives
      this.items = [];
      this.rawItems = [];
      this._render();
      return;
    }
    this.ctx = ctx;
    this.items = wantsList(text, cursor, ctx) ? refine(this.rawItems, ctx, text).slice(0, 40) : [];
    this.index = 0;
    this._render();
  }

  _moved() {
    if (this._isFormula()) this._completeSoon();
    this._syncScroll();
  }

  _isFormula() {
    return this.input.value.trimStart().startsWith("=");
  }

  _replace(start, end, text, caret) {
    const i = this.input;
    i.setRangeText(text, start, end, "end");
    const c = caret ?? start + text.length;
    i.setSelectionRange(c, c);
    this._afterEdit();
  }

  _onKey(ev) {
    const i = this.input;
    const open = !this.pop.hidden && this.items.length > 0;
    if (open) {
      if (ev.key === "ArrowDown" || ev.key === "ArrowUp") {
        ev.preventDefault();
        ev.stopImmediatePropagation();
        this._move(ev.key === "ArrowDown" ? 1 : -1);
        return;
      }
      if (ev.key === "Tab" || (ev.key === "Enter" && !ev.shiftKey)) {
        ev.preventDefault();
        ev.stopImmediatePropagation();
        this._acceptCurrent();
        return;
      }
    }
    if (ev.key === "Escape" && !this.pop.hidden) {
      ev.preventDefault();
      ev.stopImmediatePropagation();
      this._closePop();
      return;
    }
    if (ev.metaKey || ev.ctrlKey || ev.altKey) return;
    if (!this._isFormula() && !(ev.key === "=" && i.value.trim() === "")) return;
    const s = i.selectionStart;
    const e = i.selectionEnd;
    const v = i.value;
    const next = v[s];
    if (s !== e) return;
    const ctx = contextAt(v, s);
    if (ev.key === '"') {
      if (ctx.kind === "string" && next === '"') {
        ev.preventDefault();
        i.setSelectionRange(s + 1, s + 1);
        this._moved();
        return;
      }
      if (ctx.kind === "string") return; // a lone quote inside a string
      if (isWord(v[s - 1])) return;
      ev.preventDefault();
      this._replace(s, s, '""', s + 1);
      return;
    }
    if (ctx.kind === "string") return;
    if (ev.key === "(" || ev.key === "[") {
      if (isWord(next) && ev.key === "(") return;
      ev.preventDefault();
      const close = ev.key === "(" ? ")" : "]";
      this._replace(s, s, ev.key + close, s + 1);
      return;
    }
    if ((ev.key === ")" || ev.key === "]") && next === ev.key) {
      ev.preventDefault();
      i.setSelectionRange(s + 1, s + 1);
      this._moved();
      return;
    }
    if (ev.key === "Backspace" && s > 0) {
      const pair = { "(": ")", "[": "]", '"': '"' }[v[s - 1]];
      if (pair && next === pair) {
        ev.preventDefault();
        this._replace(s - 1, s + 1, "", s - 1);
      }
    }
  }

  // ------------------------------------------------------------ completion

  /**
   * Accept the highlighted item, but only if it still matches what is typed now. The visible list
   * can be stale while a newer completion request is in flight (fast typing then Tab), so re-check
   * against the current prefix and, if nothing visible matches, wait for fresh results first.
   */
  async _acceptCurrent() {
    const text = this.input.value;
    const ctx = contextAt(text, this.input.selectionStart ?? text.length);
    const prefix = ctx.kind === "ident" ? (ctx.prefix || "").toLowerCase() : "";
    const matches = (it) => !prefix || String(it.label || "").toLowerCase().startsWith(prefix);
    let idx = this.items[this.index] && matches(this.items[this.index]) ? this.index : this.items.findIndex(matches);
    if (idx < 0) {
      await this._complete();
      idx = this.items.findIndex(matches);
      if (idx < 0) return;
    }
    this._accept(idx);
  }

  async _complete() {
    if (!this._isFormula()) {
      this._closePop();
      return;
    }
    const text = this.input.value;
    const cursor = this.input.selectionStart ?? text.length;
    const seq = ++this.seq;
    let res;
    try {
      res = await apiFetch("/api/formula/complete", {
        method: "POST",
        body: JSON.stringify({ table: this.table || undefined, text, cursor }),
      });
    } catch (_) {
      return;
    }
    if (seq !== this.seq || document.activeElement !== this.input) return;
    this.rawItems = res.items || [];
    // The answer may be for older text (typing continued while it was in flight): if the kind of
    // position changed, wait for the next answer; otherwise narrow it to what is typed *now*.
    const askedCtx = contextAt(text, cursor);
    const nowText = this.input.value;
    const nowCursor = this.input.selectionStart ?? nowText.length;
    const ctx = contextAt(nowText, nowCursor);
    if (nowText !== text && ctx.kind !== askedCtx.kind) {
      this._completeSoon();
      return;
    }
    this.ctx = ctx;
    let items = refine(this.rawItems, ctx, nowText);
    if (!wantsList(nowText, nowCursor, ctx)) items = [];
    // already-complete function name followed by "(": nothing to offer
    if (items.length === 1 && ctx.kind === "ident" && items[0].label.toLowerCase() === ctx.prefix.toLowerCase() && nowText[ctx.end] === "(") items = [];
    this.items = items.slice(0, 40);
    this.index = 0;
    this.signature = res.signature || null;
    this._render();
  }

  _render() {
    const hasItems = this.items.length > 0;
    const sig = this.signature;
    this.tip.hidden = !sig;
    if (sig) {
      renderSignature(this.tipSig, sig);
      const d = argDocFor(sig);
      const doc = !d ? "" : typeof d === "string" ? d : `${d.name}${d.optional ? " (optional)" : ""}: ${d.description || d.type || ""}`;
      this.tipDoc.textContent = doc;
      this.tipDoc.hidden = !doc;
    }
    this.list.hidden = !hasItems;
    this.list.textContent = "";
    this.items.forEach((it, n) => {
      const li = document.createElement("li");
      li.id = `fe-opt-${this.id}-${n}`;
      li.setAttribute("role", "option");
      li.className = `fe-item kind-${it.kind}${n === this.index ? " sel" : ""}`;
      li.setAttribute("aria-selected", n === this.index ? "true" : "false");
      const badge = document.createElement("span");
      badge.className = "fe-badge";
      badge.textContent = KIND_BADGE[it.kind] || it.kind;
      const label = document.createElement("span");
      label.className = "fe-label";
      const pre = this.ctx?.prefix || "";
      const text = it.label;
      if (pre && text.toLowerCase().startsWith(pre.toLowerCase().replace(/^"/, ""))) {
        const n = pre.replace(/^"/, "").length;
        const b = document.createElement("b");
        b.textContent = text.slice(0, n);
        label.append(b, document.createTextNode(text.slice(n)));
      } else {
        label.textContent = text;
      }
      li.append(badge, label);
      const tb = it.kind === "column" ? typeBadge(it.detail) : "";
      if (tb) {
        const t = document.createElement("span");
        t.className = `fe-type type-${tb}`;
        t.textContent = tb;
        li.appendChild(t);
      } else if (it.detail) {
        const d = document.createElement("span");
        d.className = "fe-detail";
        d.textContent = it.detail;
        li.appendChild(d);
      }
      li.addEventListener("click", () => this._accept(n));
      li.addEventListener("mousemove", () => {
        if (this.index !== n) this._select(n);
      });
      this.list.appendChild(li);
    });
    this.input.setAttribute("aria-expanded", hasItems ? "true" : "false");
    if (hasItems) this.input.setAttribute("aria-activedescendant", `fe-opt-${this.id}-${this.index}`);
    else this.input.removeAttribute("aria-activedescendant");
    this.pop.hidden = !hasItems && !sig;
    this._place();
  }

  _select(n) {
    this.index = n;
    this.list.querySelectorAll(".fe-item").forEach((li, k) => {
      li.classList.toggle("sel", k === n);
      li.setAttribute("aria-selected", k === n ? "true" : "false");
      if (k === n) li.scrollIntoView({ block: "nearest" });
    });
    this.input.setAttribute("aria-activedescendant", `fe-opt-${this.id}-${n}`);
  }

  _move(d) {
    this._select((this.index + d + this.items.length) % this.items.length);
  }

  _place() {
    if (this.pop.hidden) return;
    const r = this.input.getBoundingClientRect();
    const w = Math.max(340, Math.min(560, r.width));
    this.pop.style.width = `${w}px`;
    let left = Math.min(r.left, window.innerWidth - w - 8);
    this.pop.style.left = `${Math.max(8, left)}px`;
    let top = r.bottom + 4;
    const h = this.pop.offsetHeight;
    if (top + h > window.innerHeight - 8 && r.top - h - 4 > 8) top = r.top - h - 4;
    this.pop.style.top = `${top}px`;
  }

  _closePop() {
    this.seq++;
    this.items = [];
    this.signature = null;
    if (this.pop) this.pop.hidden = true;
    this.input.setAttribute("aria-expanded", "false");
    this.input.removeAttribute("aria-activedescendant");
  }

  _accept(n) {
    const it = this.items[n];
    if (!it) return;
    const text = this.input.value;
    const cursor = this.input.selectionStart ?? text.length;
    const ctx = contextAt(text, cursor);
    const table = this.table;
    this._closePop();
    if (it.kind === "function" || it.kind === "keyword") {
      const name = it.insert.replace(/\($/, "");
      const needsParen = it.kind === "function" && text[ctx.end] !== "(";
      if (needsParen) this._replace(ctx.start, ctx.end, `${name}()`, ctx.start + name.length + 1);
      else this._replace(ctx.start, ctx.end, name);
    } else if (it.kind === "column" && ctx.kind === "bracket") {
      const nested = text.slice(ctx.start - 2, ctx.start) === "@[";
      const need = nested ? 2 : 1;
      let have = 0;
      while (text[ctx.end + have] === "]" && have < need) have++;
      this._replace(ctx.start, ctx.end + have, `${it.label}${"]".repeat(need)}`);
    } else if (it.kind === "column") {
      const ins = it.insert.includes("[") ? it.insert : table ? `${table}[${it.label}]` : `[${it.label}]`;
      this._replace(ctx.start, ctx.end, ins);
    } else if (it.kind === "table") {
      const hasBr = text[ctx.end] === "[";
      if (hasBr) this._replace(ctx.start, ctx.end, it.insert);
      else this._replace(ctx.start, ctx.end, `${it.insert}[]`, ctx.start + it.insert.length + 1);
      this._completeSoon();
    } else if (it.kind === "criteria") {
      this._replace(ctx.start, ctx.end, it.insert);
    } else {
      this._replace(ctx.start, ctx.end, it.insert);
    }
  }

  // ------------------------------------------------------------ validation

  async _validate() {
    const v = this.input.value;
    const seq = ++this.vseq;
    const status = this.opts.statusEl;
    if (!this.opts.validate) return;
    if (!v.trim()) {
      this._setState(null);
      if (status) status.hidden = true;
      return;
    }
    if (!this._isFormula()) {
      this._setState(null);
      if (status && this.opts.proseHint) {
        status.hidden = false;
        status.className = "fe-status hint";
        status.textContent = "Not a formula yet. Press Enter to turn plain English into formulas.";
      } else if (status) status.hidden = true;
      return;
    }
    let res;
    try {
      res = await apiFetch("/api/formula/validate", {
        method: "POST",
        body: JSON.stringify({ table: this.table || undefined, formula: v }),
      });
    } catch (err) {
      res = { ok: false, error: err.message };
    }
    if (seq !== this.vseq) return;
    this.lastValidation = res;
    this._setState(res.ok ? "ok" : "err", res);
    if (this.opts.onValidate) this.opts.onValidate(res);
    if (!status) return;
    status.hidden = false;
    status.textContent = "";
    if (res.ok) {
      status.className = "fe-status ok";
      const icon = el("span", "fe-status-icon", "✓");
      const msg = el("span", "fe-status-msg", `Valid${res.grain ? ` · ${res.grain}` : ""}${res.result_type ? ` ${res.result_type}` : ""}`);
      status.append(icon, msg);
      const p = res.preview;
      if (p) {
        const prev = el("span", "fe-status-preview");
        if (p.error) prev.textContent = `= ${p.error}`;
        else if (p.grain === "scalar" || p.value !== undefined && p.value !== null) prev.textContent = `= ${fmt(p.value)}`;
        else prev.textContent = `= ${(p.rows || []).slice(0, 4).map((r) => fmt(r[0])).join(", ")}…`;
        status.appendChild(prev);
      }
    } else {
      status.className = "fe-status err";
      status.append(el("span", "fe-status-icon", "✕"), el("span", "fe-status-msg", res.error || "Invalid formula"));
      if (res.hint) status.appendChild(el("span", "fe-status-hint", res.hint));
      if (res.suggestion) {
        const s = el("button", "fe-status-suggest", res.suggestion);
        s.type = "button";
        s.addEventListener("click", () => {
          const m = /Did you mean\s+([A-Za-z0-9_.]+)/.exec(res.suggestion);
          if (m) this.setValue(this.value.replace(/[A-Za-z_][A-Za-z0-9_.]*(?=\()/, m[1]));
          this.focus();
        });
        status.appendChild(s);
      }
    }
  }

  async validateNow() {
    await this._validate();
    return this.lastValidation;
  }

  _setState(kind, res) {
    this.wrap.classList.toggle("is-ok", kind === "ok");
    this.wrap.classList.toggle("is-err", kind === "err");
    this.state.textContent = kind === "ok" ? "✓" : kind === "err" ? "✕" : "";
    this.state.title = kind === "err" ? res?.error || "" : kind === "ok" ? "Formula is valid" : "";
  }
}

function el(tag, cls, text) {
  const e = document.createElement(tag);
  e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
}

function fmt(v) {
  if (typeof v === "number") return formatDisplayNumber(v);
  if (v === null || v === undefined) return "null";
  return String(v);
}
