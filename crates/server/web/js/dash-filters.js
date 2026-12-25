// Filter widgets shared by the filter bar popovers and in-page slicer tiles.
// Value shapes: list -> string[] (empty = all), single -> string|undefined, range -> [lo,hi], date_range -> [from,to].

import { debounce } from "./api.js";

export function h(tag, attrs = {}, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v === undefined || v === null || v === false) continue;
    if (k === "class") el.className = v;
    else if (k === "text") el.textContent = v;
    else if (k.startsWith("on")) el.addEventListener(k.slice(2), v);
    else el.setAttribute(k, v === true ? "" : v);
  }
  for (const kid of kids.flat()) if (kid != null && kid !== false) el.append(kid.nodeType ? kid : document.createTextNode(String(kid)));
  return el;
}

const fmtNum = (n) => (Number.isFinite(+n) ? (+n).toLocaleString(undefined, { maximumFractionDigits: 2 }) : String(n ?? ""));
const day = (s) => String(s ?? "").slice(0, 10);

export function isActive(def, value) {
  if (value === undefined || value === null) return false;
  if (Array.isArray(value)) return def.kind === "list" ? value.length > 0 : value.some((v) => v !== null && v !== "" && v !== undefined);
  return value !== "";
}

/** Short human summary of a filter value, e.g. "North, East +1" or "2000 – 2010". */
export function summarize(def, value) {
  if (!isActive(def, value)) return "All";
  if (def.kind === "range") return `${fmtNum(value[0])} – ${fmtNum(value[1])}`;
  if (def.kind === "date_range") return `${day(value[0]) || "…"} – ${day(value[1]) || "…"}`;
  const arr = Array.isArray(value) ? value : [value];
  if (arr.length <= 2) return arr.join(", ");
  return `${arr.slice(0, 2).join(", ")} +${arr.length - 2}`;
}

/** Build the interactive widget for `def` into `box`. `info` is the filter-values payload. */
export function buildWidget(box, def, value, info, onChange, { inline = false } = {}) {
  box.textContent = "";
  switch (def.kind) {
    case "range":
      return rangeWidget(box, def, value, info, onChange);
    case "date_range":
      return dateWidget(box, def, value, info, onChange);
    case "single":
      return listWidget(box, def, value, info, onChange, { single: true, inline });
    default:
      return listWidget(box, def, value, info, onChange, { single: false, inline });
  }
}

function listWidget(box, def, value, info, onChange, { single, inline }) {
  const values = (info?.values || []).map((v) => String(v));
  const sel = new Set(single ? (value ? [String(Array.isArray(value) ? value[0] : value)] : []) : (value || []).map(String));
  let query = "";
  const search = h("input", { type: "search", class: "dfw-search", placeholder: `Search ${def.label || def.field}…`, "aria-label": `Search ${def.label || def.field}` });
  const list = h("div", { class: "dfw-list", role: single ? "radiogroup" : "group", "aria-label": def.label || def.field });
  const allBox = h("input", { type: "checkbox", id: `dfw-all-${def.id}${inline ? "-i" : ""}` });
  const allRow = h("label", { class: "dfw-row dfw-all" }, allBox, h("span", { text: single ? "All" : "Select all" }));
  const count = h("span", { class: "dfw-count" });
  const emit = () => {
    if (single) onChange(sel.size ? [...sel][0] : undefined);
    else onChange(sel.size === 0 || sel.size === values.length ? [] : [...sel]);
  };
  const visible = () => (query ? values.filter((v) => v.toLowerCase().includes(query)) : values);
  const paint = () => {
    const vis = visible();
    const everything = !single && (sel.size === 0 || sel.size === values.length);
    list.textContent = "";
    const frag = document.createDocumentFragment();
    for (const v of vis.slice(0, 400)) {
      const on = single ? sel.has(v) : everything || sel.has(v);
      const input = h("input", { type: single ? "radio" : "checkbox", name: `dfw-${def.id}${inline ? "-i" : ""}`, value: v });
      input.checked = on;
      input.addEventListener("change", () => {
        if (single) {
          sel.clear();
          sel.add(v);
        } else if (everything) {
          sel.clear();
          sel.add(v);
        } else if (sel.has(v)) sel.delete(v);
        else sel.add(v);
        emit();
        paint();
      });
      frag.append(h("label", { class: `dfw-row${on ? " on" : ""}` }, input, h("span", { text: v })));
    }
    if (vis.length > 400) frag.append(h("div", { class: "dfw-more", text: `${vis.length - 400} more – type to narrow` }));
    if (!vis.length) frag.append(h("div", { class: "dfw-more", text: values.length ? "No matches" : "No values" }));
    list.append(frag);
    allBox.checked = single ? sel.size === 0 : everything;
    allBox.indeterminate = !single && !everything && sel.size > 0;
    count.textContent = single ? "" : everything ? `${values.length} values` : `${sel.size} of ${values.length} selected`;
  };
  allBox.addEventListener("change", () => {
    if (!single && query && allBox.checked) {
      sel.clear();
      visible().forEach((v) => sel.add(v));
    } else sel.clear();
    emit();
    paint();
  });
  search.addEventListener("input", () => {
    query = search.value.trim().toLowerCase();
    paint();
  });
  paint();
  box.append(values.length > 8 || inline ? search : "", allRow, list, count);
  return { focus: () => search.focus() };
}

function rangeWidget(box, def, value, info, onChange) {
  const min = Number.isFinite(+info?.min) ? +info.min : 0;
  const max = Number.isFinite(+info?.max) ? +info.max : 100;
  const whole = Number.isInteger(min) && Number.isInteger(max);
  const step = whole ? 1 : Math.max((max - min) / 200, 1e-9);
  let lo = Array.isArray(value) && value[0] != null ? +value[0] : min;
  let hi = Array.isArray(value) && value[1] != null ? +value[1] : max;
  lo = Math.max(min, Math.min(lo, max));
  hi = Math.max(min, Math.min(hi, max));
  const mk = (cls, v) => h("input", { type: "range", class: cls, min, max, step, value: v, "aria-label": cls === "lo" ? `${def.label || def.field} minimum` : `${def.label || def.field} maximum` });
  const sLo = mk("lo", lo);
  const sHi = mk("hi", hi);
  const nLo = h("input", { type: "number", class: "dfw-num", min, max, step, value: lo, "aria-label": "From" });
  const nHi = h("input", { type: "number", class: "dfw-num", min, max, step, value: hi, "aria-label": "To" });
  const fill = h("div", { class: "dfw-fill" });
  const emit = debounce(() => onChange(lo <= min && hi >= max ? undefined : [lo, hi]), 120);
  const paint = () => {
    const span = max - min || 1;
    fill.style.left = `${((lo - min) / span) * 100}%`;
    fill.style.right = `${100 - ((hi - min) / span) * 100}%`;
  };
  const set = (l, hgh, from) => {
    lo = Math.min(l, hgh);
    hi = Math.max(l, hgh);
    if (from !== "sl") sLo.value = lo;
    if (from !== "sh") sHi.value = hi;
    if (from !== "nl") nLo.value = lo;
    if (from !== "nh") nHi.value = hi;
    paint();
    emit();
  };
  sLo.addEventListener("input", () => set(Math.min(+sLo.value, hi), hi, "sl"));
  sHi.addEventListener("input", () => set(lo, Math.max(+sHi.value, lo), "sh"));
  nLo.addEventListener("input", () => nLo.value !== "" && set(Math.max(min, +nLo.value), hi, "nl"));
  nHi.addEventListener("input", () => nHi.value !== "" && set(lo, Math.min(max, +nHi.value), "nh"));
  const reset = h("button", { type: "button", class: "btn btn-ghost btn-sm", text: "Reset", onclick: () => set(min, max) });
  paint();
  box.append(
    h("div", { class: "dfw-slider" }, h("div", { class: "dfw-track" }, fill), sLo, sHi),
    h("div", { class: "dfw-nums" }, nLo, h("span", { text: "to" }), nHi, reset),
    h("div", { class: "dfw-count", text: `Range ${fmtNum(min)} – ${fmtNum(max)}` })
  );
  return { focus: () => nLo.focus() };
}

function dateWidget(box, def, value, info, onChange) {
  const min = day(info?.min);
  const max = day(info?.max);
  const from = h("input", { type: "date", class: "dfw-date", min, max, value: day(value?.[0]), "aria-label": "From date" });
  const to = h("input", { type: "date", class: "dfw-date", min, max, value: day(value?.[1]), "aria-label": "To date" });
  const emit = () => onChange(from.value || to.value ? [from.value || null, to.value || null] : undefined);
  from.addEventListener("change", emit);
  to.addEventListener("change", emit);
  box.append(
    h("div", { class: "dfw-nums" }, h("label", {}, "From", from), h("label", {}, "To", to)),
    h("button", { type: "button", class: "btn btn-ghost btn-sm", text: "Clear", onclick: () => ((from.value = ""), (to.value = ""), emit()) }),
    h("div", { class: "dfw-count", text: min ? `Data spans ${min} – ${max}` : "" })
  );
  return { focus: () => from.focus() };
}
