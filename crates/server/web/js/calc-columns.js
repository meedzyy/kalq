// Calculated columns: per-table manager (list, add, edit, rename, reorder, delete with a
// dependents warning) and the add/edit dialog with the autofill formula editor.

import { apiFetch, toast } from "./api.js";
import { FormulaEditor, highlightInto } from "./formula-editor.js";
import { confirmDialog, undoToast } from "./ui.js";

const enc = encodeURIComponent;

function mk(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
}

export const fetchCalc = (table) => apiFetch(`/api/tables/${enc(table)}/calc`);

function shortType(ty = "") {
  const u = String(ty).toUpperCase();
  if (!u) return "";
  if (u.includes("INT")) return "int";
  if (/DOUBLE|FLOAT|DECIMAL|NUMERIC|REAL/.test(u)) return "num";
  if (/CHAR|TEXT|STRING/.test(u)) return "text";
  if (/DATE|TIME/.test(u)) return "date";
  if (u.includes("BOOL")) return "bool";
  return u.toLowerCase().slice(0, 6);
}

function dialog(title, cls) {
  const dlg = mk("dialog", `modal-dialog ${cls}`);
  dlg.setAttribute("aria-label", title);
  const head = mk("div", "modal-header");
  head.appendChild(mk("h2", "", title));
  const x = mk("button", "btn btn-ghost btn-sm", "✕");
  x.type = "button";
  x.title = "Close";
  x.setAttribute("aria-label", "Close");
  x.addEventListener("click", () => dlg.close());
  head.appendChild(x);
  const body = mk("div", "modal-body");
  const foot = mk("div", "modal-footer");
  dlg.append(head, body, foot);
  dlg.addEventListener("close", () => dlg.remove());
  dlg.addEventListener("click", (ev) => { if (ev.target === dlg) dlg.close(); });
  document.body.appendChild(dlg);
  return { dlg, body, foot };
}

/** Add (no `column`) or edit a calculated column. Resolves when the dialog closes. */
export function openCalcEditor({ table, column = null, formula = "", onSaved }) {
  const editing = !!column;
  const { dlg, body, foot } = dialog(editing ? `Edit calculated column` : "Add calculated column", "calc-dialog");
  body.innerHTML = `
    <label class="field-label" for="calc-name">Column name</label>
    <input id="calc-name" class="input" type="text" placeholder="e.g. Net amount" autocomplete="off" spellcheck="false">
    <label class="field-label calc-formula-label" for="calc-formula">Formula (one value per row, like <code>=[@[Money Amount]]*0.9</code>)</label>
    <input id="calc-formula" class="input calc-formula" type="text" placeholder="=[@Column] * 1.1" autocomplete="off" spellcheck="false">
    <div id="calc-status" class="fe-status" hidden></div>
    <p class="calc-hint muted">Type <kbd>[</kbd> for columns. Press <kbd>Tab</kbd> to accept a suggestion.</p>`;
  const name = body.querySelector("#calc-name");
  const input = body.querySelector("#calc-formula");
  const status = body.querySelector("#calc-status");
  name.value = column || "";
  input.value = formula;
  const save = mk("button", "btn btn-primary", editing ? "Save changes" : "Add column");
  save.type = "button";
  const cancel = mk("button", "btn btn-secondary", "Cancel");
  cancel.type = "button";
  cancel.addEventListener("click", () => dlg.close());
  foot.append(cancel, save);
  const editor = new FormulaEditor(input, { getTable: () => table, statusEl: status });
  editor._paint();
  const err = mk("div", "fe-status err calc-error");
  err.hidden = true;
  body.insertBefore(err, body.querySelector(".calc-hint"));

  const doSave = async () => {
    const n = name.value.trim();
    const f = input.value.trim();
    err.hidden = true;
    if (!n) { name.focus(); err.hidden = false; err.textContent = "Give the column a name."; return; }
    if (!f.startsWith("=")) { input.focus(); err.hidden = false; err.textContent = "A formula starts with =, for example =[@Units] * 2."; return; }
    save.disabled = true;
    try {
      const res = editing
        ? await apiFetch(`/api/tables/${enc(table)}/calc/${enc(column)}`, { method: "PATCH", body: JSON.stringify({ name: n, formula: f }) })
        : await apiFetch(`/api/tables/${enc(table)}/calc`, { method: "POST", body: JSON.stringify({ name: n, formula: f }) });
      if (res.dependents?.length) {
        err.hidden = false;
        err.textContent = `Formula saved, but the rename was skipped: ${res.dependents.join(", ")} still uses "${column}".`;
        save.disabled = false;
        if (onSaved) await onSaved(res, column);
        return;
      }
      dlg.close();
      toast(editing ? `Updated "${n}"` : `Added calculated column "${n}"`, "success");
      if (onSaved) await onSaved(res, n);
    } catch (e) {
      err.hidden = false;
      err.textContent = e.message;
      save.disabled = false;
    }
  };
  save.addEventListener("click", doSave);
  name.addEventListener("keydown", (ev) => { if (ev.key === "Enter") { ev.preventDefault(); input.focus(); } });
  input.addEventListener("keydown", (ev) => {
    if (ev.key === "Enter" && !ev.defaultPrevented) { ev.preventDefault(); doSave(); }
  });
  dlg.addEventListener("close", () => editor.destroy());
  dlg.showModal();
  (editing ? input : name).focus();
  if (formula) editor.validateNow();
  return dlg;
}

/** Delete with Undo. If other formulas still use the column the op refuses and we say which. */
export async function removeCalcColumn({ table, name, onChange }) {
  let me = null;
  try {
    me = (await fetchCalc(table)).find((c) => c.name.toLowerCase() === name.toLowerCase()) || null;
  } catch (_) {}
  try {
    const res = await apiFetch(`/api/tables/${enc(table)}/calc/${enc(name)}`, { method: "DELETE" });
    if (res.removed === false && res.dependents?.length) {
      await confirmDialog({
        title: `"${name}" is still in use`,
        message: `${res.dependents.join(", ")} ${res.dependents.length === 1 ? "uses" : "use"} this column. Edit or delete ${res.dependents.length === 1 ? "it" : "them"} first, then delete "${name}".`,
        confirmLabel: "OK",
        danger: false,
      });
      return false;
    }
    if (onChange) await onChange();
    undoToast(`Deleted calculated column "${name}"`, async () => {
      if (me) await apiFetch(`/api/tables/${enc(table)}/calc`, { method: "POST", body: JSON.stringify({ name: me.name, formula: me.formula }) });
      if (onChange) await onChange();
    });
    return true;
  } catch (e) {
    toast(e.message, "error");
    return false;
  }
}

/** The per-table manager dialog. */
export async function openCalcManager({ table, onChange }) {
  document.querySelector("dialog.calc-manager")?.close();
  const { dlg, body, foot } = dialog(`Calculated columns · ${table}`, "calc-manager");
  const add = mk("button", "btn btn-primary", "+ Add calculated column");
  add.type = "button";
  const done = mk("button", "btn btn-secondary", "Done");
  done.type = "button";
  done.addEventListener("click", () => dlg.close());
  foot.append(add, done);
  let list = [];

  const changed = async () => {
    if (onChange) await onChange();
    await load();
  };

  async function reorder(i, d) {
    const order = list.map((c) => c.name);
    const j = i + d;
    if (j < 0 || j >= order.length) return;
    [order[i], order[j]] = [order[j], order[i]];
    try {
      list = await apiFetch(`/api/tables/${enc(table)}/calc`, { method: "PUT", body: JSON.stringify({ order }) });
      if (onChange) await onChange();
      draw();
    } catch (e) {
      toast(e.message, "error");
    }
  }

  function draw() {
    body.textContent = "";
    if (!list.length) {
      body.appendChild(mk("p", "calc-empty", "No calculated columns yet. They are formulas that add a value to every row, like =[@Units] * 2."));
      return;
    }
    const ul = mk("ul", "calc-list");
    list.forEach((c, i) => {
      const li = mk("li", "calc-item");
      li.dataset.name = c.name;
      const fx = mk("span", "calc-fx", "fx");
      const main = mk("div", "calc-main");
      const nameRow = mk("div", "calc-name-row");
      nameRow.append(mk("span", "calc-name", c.name));
      if (c.type) nameRow.appendChild(mk("span", "type-tag", shortType(c.type)));
      if (c.error) nameRow.appendChild(mk("span", "pill error", "error"));
      else nameRow.appendChild(mk("span", "pill calc-ok", "ok"));
      const code = mk("code", "calc-formula-code");
      highlightInto(code, c.formula);
      main.append(nameRow, code);
      if (c.error) main.appendChild(mk("div", "calc-err", c.error));
      const acts = mk("div", "calc-acts");
      const btn = (label, title, fn, cls = "btn btn-ghost btn-sm") => {
        const b = mk("button", cls, label);
        b.type = "button";
        b.title = title;
        b.setAttribute("aria-label", `${title}: ${c.name}`);
        b.addEventListener("click", fn);
        return b;
      };
      acts.append(
        btn("↑", "Move up", () => reorder(i, -1)),
        btn("↓", "Move down", () => reorder(i, 1)),
        btn("Edit", "Edit", () => openCalcEditor({ table, column: c.name, formula: c.formula, onSaved: changed })),
        btn("Rename", "Rename", () => startRename(li, c)),
        btn("Delete", "Delete", async () => { if (await removeCalcColumn({ table, name: c.name, onChange: changed })) { /* list reloads */ } }, "btn btn-ghost btn-sm danger-text")
      );
      li.append(fx, main, acts);
      ul.appendChild(li);
    });
    body.appendChild(ul);
  }

  function startRename(li, c) {
    const nameEl = li.querySelector(".calc-name");
    const input = mk("input", "input input-sm calc-rename");
    input.type = "text";
    input.value = c.name;
    input.setAttribute("aria-label", "New column name");
    nameEl.replaceWith(input);
    input.focus();
    input.select();
    let finished = false;
    const finish = async (commit) => {
      if (finished) return;
      finished = true;
      const n = input.value.trim();
      if (commit && n && n !== c.name) {
        try {
          const res = await apiFetch(`/api/tables/${enc(table)}/calc/${enc(c.name)}`, { method: "PATCH", body: JSON.stringify({ name: n }) });
          if (res.dependents?.length) {
            toast(`Can't rename: ${res.dependents.join(", ")} uses "${c.name}". Edit those first.`, "error");
          } else {
            toast(`Renamed to "${n}"`, "success");
            await changed();
            return;
          }
        } catch (e) {
          toast(e.message, "error");
        }
      }
      draw();
    };
    input.addEventListener("keydown", (ev) => {
      if (ev.key === "Enter") { ev.preventDefault(); finish(true); }
      else if (ev.key === "Escape") { ev.stopPropagation(); ev.preventDefault(); finish(false); }
    });
    input.addEventListener("blur", () => finish(true));
  }

  async function load() {
    try {
      list = await fetchCalc(table);
    } catch (e) {
      list = [];
      toast(e.message, "error");
    }
    draw();
  }

  add.addEventListener("click", () => openCalcEditor({ table, onSaved: changed }));
  dlg.showModal();
  await load();
  return dlg;
}
