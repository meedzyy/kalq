// "New visual type" editor: define a reusable visual as named slots (wells) plus an ECharts option
// template. Saved with PUT /api/visuals/{name}; project types can be deleted, built-ins duplicated.
// The live preview mirrors the server's template convention client-side: data arrives as
// dataset.source with slot ids as the column names, and {{slot.<id>}} becomes the field's title.

import { apiFetch, isDarkTheme, toast } from "./api.js";
import { MARK_GROUPS } from "./chart-marks.js";
import { compat } from "./chart-kinds.js";
import { ensureGl, glLoaded, needsGl } from "./gl.js";
import { confirmDialog } from "./ui.js";
import { fillTemplate, previewSql } from "./visual-template.js";

export { visualIconSrc } from "./visual-template.js";

const NAME_RE = /^[a-z][a-z0-9_-]{0,47}$/;
const SLOT_RE = /^[a-z_][a-z0-9_]{0,31}$/;
const SLOT_KINDS = [
  ["any", "Any field"],
  ["number", "Number"],
  ["category", "Category"],
  ["time", "Date / time"],
  ["country", "Country"],
  ["latitude", "Latitude"],
  ["longitude", "Longitude"],
];
const AGGS = [["", "None"], ["sum", "Sum"], ["mean", "Mean"], ["count", "Count"], ["min", "Min"], ["max", "Max"], ["median", "Median"]];

const STARTER = {
  name: "",
  label: "",
  description: "",
  group: "Custom",
  slots: [
    { id: "category", label: "Category", kind: "category", required: true },
    { id: "value", label: "Value", kind: "number", required: true, aggregate: "sum" },
  ],
  option: {
    tooltip: { trigger: "axis" },
    xAxis: { type: "category", name: "{{slot.category}}" },
    yAxis: { type: "value", name: "{{slot.value}}" },
    series: [{ type: "bar", encode: { x: "category", y: "value" }, itemStyle: { borderRadius: [4, 4, 0, 0] } }],
  },
};

function h(tag, attrs = {}, ...kids) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v === undefined || v === null || v === false) continue;
    if (k === "class") e.className = v;
    else if (k === "text") e.textContent = v;
    else if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else e.setAttribute(k, v === true ? "" : v);
  }
  for (const c of kids) if (c !== null && c !== undefined) e.append(c);
  return e;
}

function optionsSelect(list, value, attrs = {}) {
  const s = h("select", { class: "select select-sm", ...attrs });
  for (const [v, t] of list) s.append(h("option", { value: v, text: t }));
  s.value = value ?? list[0][0];
  return s;
}

/**
 * Open the editor.
 * @param {{ mode: "new"|"edit"|"duplicate", def?: any, builder: any, onSaved?: Function, onDeleted?: Function }} opts
 */
export function openVisualEditor({ mode = "new", def, builder, onSaved, onDeleted }) {
  document.getElementById("cbx-ve")?.remove();
  const base = def ? JSON.parse(JSON.stringify(def)) : JSON.parse(JSON.stringify(STARTER));
  if (mode === "duplicate") {
    base.name = `${base.name || "visual"}_copy`.slice(0, 48);
    base.label = `${base.label || base.name} (copy)`;
    base.builtin = false;
  }
  const editing = mode === "edit";
  const slots = (base.slots || []).map((s) => ({ ...s }));
  const fields = builder.fields || [];
  const bindings = {};

  const dlg = h("dialog", { class: "modal-dialog cbx-ve", id: "cbx-ve", "aria-labelledby": "cbx-ve-title" });
  const title = editing ? `Edit visual type` : mode === "duplicate" ? "Duplicate visual type" : "New visual type";
  const closeBtn = h("button", { type: "button", class: "btn btn-ghost btn-sm", "aria-label": "Close", title: "Close", text: "✕", onclick: () => dlg.close() });
  const header = h("div", { class: "modal-header" }, h("h2", { id: "cbx-ve-title", text: title }), closeBtn);

  // ---- form
  const nameIn = h("input", { class: "input input-sm", id: "ve-name", value: base.name || "", placeholder: "e.g. waterfall_by_month", spellcheck: "false", "aria-describedby": "ve-name-hint" });
  if (editing) nameIn.readOnly = true;
  const labelIn = h("input", { class: "input input-sm", id: "ve-label", value: base.label || "", placeholder: "e.g. Waterfall" });
  const descIn = h("input", { class: "input input-sm", id: "ve-desc", value: base.description || "", placeholder: "One line shown in the gallery tooltip" });
  const groups = MARK_GROUPS.map((g) => [g.label, g.label]);
  const groupSel = optionsSelect(groups, groups.some(([g]) => g === base.group) ? base.group : "Custom", { id: "ve-group" });
  const field = (label, control, id, hint) =>
    h("div", { class: "ve-field" }, h("label", { class: "cbx-label", for: id, text: label }), control, hint ? h("small", { class: "ve-hint", id: `${id}-hint`, text: hint }) : null);

  const slotBody = h("tbody");
  const slotTable = h(
    "table",
    { class: "ve-slots" },
    h("thead", {}, h("tr", {}, ...["Slot id", "Label", "Kind", "Req.", "Aggregate", ""].map((t) => h("th", { scope: "col", text: t })))),
    slotBody
  );
  const addSlot = h("button", { type: "button", class: "btn btn-ghost btn-sm", id: "ve-add-slot", text: "+ Add slot" });

  const optText = h("textarea", { class: "cbx-code ve-option", id: "ve-option", rows: "14", spellcheck: "false", "aria-describedby": "ve-error ve-help" });
  optText.value = typeof base.option === "string" ? base.option : JSON.stringify(base.option || {}, null, 2);
  const errEl = h("div", { class: "cbx-code-error", id: "ve-error", role: "alert" });
  errEl.hidden = true;
  const help = h(
    "details",
    { class: "ve-help", id: "ve-help", open: true },
    h("summary", { text: "How the template works" }),
    h("ul", {},
      h("li", {}, "Your data arrives as ", h("code", { text: "dataset.source" }), ": a header row of slot ids, then one row per data point."),
      h("li", {}, "Point series at slots with ", h("code", { text: 'encode: { "x": "category", "y": "value" }' }), "."),
      h("li", {}, h("code", { text: "{{slot.value}}" }), " is replaced by the title of the field placed in that slot (handy for axis names)."),
      h("li", {}, "Slots with an aggregate are grouped by the other slots, like a pivot.")
    )
  );

  // ---- preview
  const previewBox = h("div", { class: "ve-preview-canvas", id: "ve-preview", role: "img", "aria-label": "Visual type preview" });
  const previewStatus = h("div", { class: "ve-preview-status", role: "status", "aria-live": "polite" });
  const bindHost = h("div", { class: "ve-bindings" });
  const srcName = builder.source?.kind === "sql" ? builder.source.label || "query result" : builder.source?.name || "";

  const saveBtn = h("button", { type: "button", class: "btn btn-primary", id: "ve-save", text: editing ? "Save changes" : "Save visual type" });
  const delBtn = editing && base.builtin === false ? h("button", { type: "button", class: "btn btn-ghost ve-delete", id: "ve-delete", text: "Delete" }) : null;
  const cancel = h("button", { type: "button", class: "btn btn-ghost", text: "Cancel", onclick: () => dlg.close() });

  const form = h(
    "div",
    { class: "ve-form" },
    h("div", { class: "ve-grid2" },
      field("Name", nameIn, "ve-name", editing ? "The name is fixed once saved." : "Lowercase letters, digits, _ or -."),
      field("Label", labelIn, "ve-label")
    ),
    h("div", { class: "ve-grid2 ve-grid-wide" }, field("Description", descIn, "ve-desc"), field("Gallery group", groupSel, "ve-group")),
    h("div", { class: "ve-block" }, h("div", { class: "ve-block-head" }, h("span", { class: "cbx-label", text: "Slots (the wells users fill)" }), addSlot), slotTable),
    h("div", { class: "ve-block" }, h("label", { class: "cbx-label", for: "ve-option", text: "ECharts option template (JSON)" }), optText, errEl, help)
  );
  const preview = h(
    "div",
    { class: "ve-preview" },
    h("div", { class: "ve-preview-head" }, h("span", { class: "cbx-label", text: "Live preview" }), h("span", { class: "ve-src", text: srcName ? `using ${srcName}` : "no source selected" })),
    bindHost,
    h("div", { class: "ve-preview-card" }, previewBox),
    previewStatus
  );
  const body = h("div", { class: "modal-body ve-body" }, form, preview);
  const footer = h("div", { class: "modal-footer" }, delBtn, h("span", { class: "ve-spacer" }), cancel, saveBtn);
  dlg.append(header, body, footer);
  document.body.append(dlg);

  // ---- slots table
  function renderSlots() {
    slotBody.textContent = "";
    slots.forEach((s, i) => {
      const id = h("input", { class: "input input-sm", value: s.id || "", "aria-label": `Slot ${i + 1} id`, spellcheck: "false" });
      id.addEventListener("input", () => {
        const prev = s.id;
        s.id = id.value.trim();
        if (prev in bindings) {
          bindings[s.id] = bindings[prev];
          delete bindings[prev];
        }
        validate();
        renderBindings();
        schedule();
      });
      const lab = h("input", { class: "input input-sm", value: s.label || "", "aria-label": `Slot ${i + 1} label` });
      lab.addEventListener("input", () => {
        s.label = lab.value;
        renderBindings();
      });
      const kind = optionsSelect(SLOT_KINDS, s.kind || "any", { "aria-label": `Slot ${i + 1} kind` });
      kind.addEventListener("change", () => {
        s.kind = kind.value;
        autoBind(true);
        renderBindings();
        schedule();
      });
      const req = h("input", { type: "checkbox", "aria-label": `Slot ${i + 1} required` });
      req.checked = !!s.required;
      req.addEventListener("change", () => (s.required = req.checked));
      const agg = optionsSelect(AGGS, s.aggregate || "", { "aria-label": `Slot ${i + 1} default aggregate` });
      agg.addEventListener("change", () => {
        s.aggregate = agg.value || undefined;
        schedule();
      });
      const rm = h("button", { type: "button", class: "btn btn-ghost btn-sm", "aria-label": `Remove slot ${i + 1}`, title: "Remove slot", text: "×" });
      rm.addEventListener("click", () => {
        delete bindings[s.id];
        slots.splice(i, 1);
        renderSlots();
        renderBindings();
        validate();
        schedule();
      });
      // data-label: the column name shown above each field when a phone lays slots out as cards
      const td = (label, child, cls) => h("td", { "data-label": label, ...(cls ? { class: cls } : {}) }, child);
      slotBody.append(h("tr", {}, td("Slot id", id), td("Label", lab), td("Kind", kind), td("Required", req, "ve-center"), td("Aggregate", agg), td("", rm)));
    });
  }
  addSlot.addEventListener("click", () => {
    let n = slots.length + 1;
    while (slots.some((s) => s.id === `slot${n}`)) n += 1;
    slots.push({ id: `slot${n}`, label: `Slot ${n}`, kind: "any", required: false });
    renderSlots();
    autoBind();
    renderBindings();
    validate();
    slotBody.lastElementChild?.querySelector("input")?.focus();
  });

  // ---- preview bindings: which field of the current source previews each slot
  function autoBind(force = false) {
    const used = new Set();
    for (const s of slots) {
      if (!force && bindings[s.id] && fields.some((f) => f.name === bindings[s.id])) {
        used.add(bindings[s.id]);
        continue;
      }
      const exact = fields.find((f) => !used.has(f.name) && f.kind === s.kind);
      const fit = exact || fields.find((f) => !used.has(f.name) && compat(f.kind, s.kind || "any") === "ok");
      if (fit) {
        bindings[s.id] = fit.name;
        used.add(fit.name);
      } else delete bindings[s.id];
    }
  }
  function renderBindings() {
    bindHost.textContent = "";
    if (!fields.length) {
      bindHost.append(h("p", { class: "ve-hint", text: "Pick a source in the Data pane to preview with real fields." }));
      return;
    }
    for (const s of slots) {
      if (!s.id) continue;
      const sel = optionsSelect([["", "(not bound)"], ...fields.map((f) => [f.name, f.name])], bindings[s.id] || "", { "aria-label": `Preview field for ${s.label || s.id}` });
      sel.addEventListener("change", () => {
        if (sel.value) bindings[s.id] = sel.value;
        else delete bindings[s.id];
        schedule();
      });
      bindHost.append(h("label", { class: "ve-bind" }, h("span", { text: s.label || s.id }), sel));
    }
  }

  // ---- validation
  function parseOption() {
    try {
      const v = JSON.parse(optText.value);
      if (!v || typeof v !== "object" || Array.isArray(v)) throw new Error("The option must be a JSON object");
      return { value: v };
    } catch (err) {
      return { error: err.message };
    }
  }
  // Problems are listed only once the user has changed something (or when editing or
  // duplicating an existing type), so a fresh form does not open with an error; Save stays
  // disabled until the form is valid either way.
  let revealed = editing || mode === "duplicate";
  dlg.addEventListener("input", () => (revealed = true), true);
  dlg.addEventListener("change", () => (revealed = true), true);
  dlg.addEventListener("click", (ev) => {
    if (ev.target.closest?.(".ve-slots button, #ve-add-slot")) revealed = true;
  }, true);
  function validate() {
    const problems = [];
    const name = nameIn.value.trim();
    if (!NAME_RE.test(name)) problems.push("Name: start with a letter; use lowercase letters, digits, _ or - (max 48).");
    if (!labelIn.value.trim()) problems.push("Label is required.");
    if (!slots.length) problems.push("Add at least one slot.");
    const ids = new Set();
    for (const s of slots) {
      if (!SLOT_RE.test(s.id || "")) problems.push(`Slot "${s.id || "(empty)"}": ids use lowercase letters, digits and _.`);
      else if (ids.has(s.id)) problems.push(`Slot id "${s.id}" is used twice.`);
      ids.add(s.id);
    }
    const r = parseOption();
    if (r.error) problems.push(`Option JSON: ${r.error}`);
    const show = revealed && problems.length > 0;
    optText.setAttribute("aria-invalid", revealed && r.error ? "true" : "false");
    nameIn.setAttribute("aria-invalid", revealed && !NAME_RE.test(name) ? "true" : "false");
    errEl.hidden = !show;
    errEl.textContent = show ? problems.join(" ") : "";
    saveBtn.disabled = problems.length > 0;
    return problems.length === 0;
  }

  // ---- live preview
  let chart = null;
  let timer = null;
  let seq = 0;
  function schedule() {
    clearTimeout(timer);
    timer = setTimeout(renderPreview, 250);
  }
  async function renderPreview() {
    const my = ++seq;
    const r = parseOption();
    if (r.error) {
      previewStatus.textContent = "Fix the JSON to see a preview.";
      return;
    }
    const sql = builder.source?.name || builder.source?.kind === "sql" ? previewSql(builder.source, slots.filter((s) => SLOT_RE.test(s.id || "")), bindings) : null;
    let rows = [];
    let header = slots.map((s) => s.id);
    if (sql) {
      try {
        const res = await apiFetch("/api/query", { method: "POST", body: JSON.stringify({ sql, limit: 400 }) });
        if (my !== seq) return;
        header = (res.columns || []).map((c) => (typeof c === "string" ? c : c.name));
        rows = res.rows || [];
      } catch (err) {
        if (my !== seq) return;
        previewStatus.textContent = `Preview query failed: ${err.message}`;
        return;
      }
    }
    const titles = {};
    for (const s of slots) titles[s.id] = bindings[s.id] || s.label || s.id;
    let opt;
    try {
      opt = JSON.parse(fillTemplate(optText.value, titles, isDarkTheme()));
    } catch (err) {
      previewStatus.textContent = `Template error: ${err.message}`;
      return;
    }
    if (!opt.dataset) opt.dataset = { source: [header, ...rows] };
    opt.backgroundColor = "transparent";
    if (needsGl(opt) && !glLoaded()) {
      previewStatus.textContent = "Loading the 3D renderer…";
      await ensureGl().catch(() => null);
      if (my !== seq) return;
    }
    if (!window.echarts) return;
    if (chart) chart.dispose();
    chart = window.echarts.init(previewBox, isDarkTheme() ? "dark" : null, { renderer: "canvas" });
    try {
      chart.setOption(opt, true);
      previewStatus.textContent = sql ? `${rows.length.toLocaleString()} row${rows.length === 1 ? "" : "s"} from ${srcName}` : "No fields bound: showing the empty template.";
    } catch (err) {
      previewStatus.textContent = `ECharts could not draw this option: ${err.message}`;
    }
  }

  // ---- actions
  saveBtn.addEventListener("click", async () => {
    if (!validate()) return;
    const out = {
      name: nameIn.value.trim(),
      label: labelIn.value.trim(),
      description: descIn.value.trim(),
      group: groupSel.value,
      slots: slots.map((s) => ({
        id: s.id,
        label: s.label || s.id,
        kind: s.kind || "any",
        required: !!s.required,
        ...(s.aggregate ? { aggregate: s.aggregate } : {}),
      })),
      option: parseOption().value,
      builtin: false,
    };
    if (base.icon) out.icon = base.icon;
    saveBtn.disabled = true;
    try {
      await apiFetch(`/api/visuals/${encodeURIComponent(out.name)}`, { method: "PUT", body: JSON.stringify(out) });
      toast(`Saved visual type "${out.label}"`, "success");
      dlg.close();
      if (onSaved) await onSaved(out);
    } catch (err) {
      const msg = /409|conflict|built.?in/i.test(`${err.code} ${err.message}`)
        ? `"${out.name}" is a built-in visual type. Choose another name.`
        : /404|HTTP 405/.test(err.message)
          ? "This Kalq server cannot store custom visual types yet (no /api/visuals). Update Kalq and try again."
          : err.message;
      errEl.hidden = false;
      errEl.textContent = msg;
      saveBtn.disabled = false;
    }
  });
  delBtn?.addEventListener("click", async () => {
    const ok = await confirmDialog({
      title: `Delete visual type "${base.label || base.name}"?`,
      message: "Charts that use it will stop rendering until it is recreated.",
      confirmLabel: "Delete visual type",
    });
    if (!ok) return;
    try {
      await apiFetch(`/api/visuals/${encodeURIComponent(base.name)}`, { method: "DELETE" });
      toast(`Deleted visual type "${base.label || base.name}"`, "success");
      dlg.close();
      if (onDeleted) await onDeleted(base.name);
    } catch (err) {
      toast(err.message, "error");
    }
  });
  for (const i of [nameIn, labelIn, descIn]) i.addEventListener("input", validate);
  optText.addEventListener("input", () => {
    validate();
    schedule();
  });
  optText.addEventListener("keydown", (ev) => {
    if (ev.key === "Tab" && !ev.shiftKey) {
      ev.preventDefault();
      optText.setRangeText("  ", optText.selectionStart, optText.selectionEnd, "end");
      optText.dispatchEvent(new Event("input"));
    }
  });
  dlg.addEventListener("close", () => {
    clearTimeout(timer);
    seq += 1;
    if (chart) chart.dispose();
    dlg.remove();
  });

  renderSlots();
  autoBind();
  renderBindings();
  validate();
  dlg.showModal();
  (editing ? labelIn : nameIn).focus();
  if (!nameIn.value && labelIn.value === "") {
    labelIn.addEventListener("input", () => {
      if (!editing && !nameIn.dataset.touched) {
        nameIn.value = labelIn.value.toLowerCase().trim().replace(/[^a-z0-9]+/g, "_").replace(/^_+|_+$/g, "").replace(/^(\d)/, "v_$1").slice(0, 48);
        validate();
      }
    });
    nameIn.addEventListener("input", () => (nameIn.dataset.touched = "1"));
  }
  renderPreview();
  return dlg;
}
