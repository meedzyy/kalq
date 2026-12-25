// Shared UI helpers: undo toasts and confirmation dialogs.

/** Visible text for calculated rows that failed and are missing from totals; null when none. */
export function warningBox(warnings) {
  const list = (Array.isArray(warnings) ? warnings : []).filter(Boolean);
  if (!list.length) return null;
  const el = document.createElement("div");
  el.className = "calc-warn";
  el.setAttribute("role", "status");
  for (const w of list) {
    const p = document.createElement("p");
    p.textContent = w;
    p.title = w;
    el.appendChild(p);
  }
  return el;
}

let activeUndo = null;

/** Toast with an Undo button; Cmd/Ctrl+Z triggers it while it is visible. */
export function undoToast(message, onUndo, { duration = 8000 } = {}) {
  const container = document.getElementById("toast-container");
  if (!container) return;
  if (activeUndo) activeUndo.dismiss();
  const el = document.createElement("div");
  el.className = "toast undo";
  el.setAttribute("role", "status");
  const text = document.createElement("span");
  text.className = "toast-text";
  text.textContent = message;
  const btn = document.createElement("button");
  btn.type = "button";
  btn.className = "btn btn-ghost btn-sm toast-action";
  btn.textContent = "Undo";
  el.append(text, btn);
  container.appendChild(el);

  let done = false;
  const timer = setTimeout(() => dismiss(), duration);
  function dismiss() {
    if (done) return;
    done = true;
    clearTimeout(timer);
    el.classList.add("leaving");
    el.setAttribute("aria-hidden", "true");
    btn.disabled = true;
    setTimeout(() => el.remove(), 180);
    if (activeUndo && activeUndo.el === el) activeUndo = null;
  }
  async function run() {
    if (done) return;
    dismiss();
    try {
      await onUndo();
    } catch (err) {
      const { toast } = await import("./api.js");
      toast(`Undo failed: ${err.message}`, "error");
    }
  }
  btn.addEventListener("click", run);
  activeUndo = { el, dismiss, run };
}

export function triggerUndo() {
  if (!activeUndo) return false;
  activeUndo.run();
  return true;
}

/** Modal confirmation for destructive actions that cannot be undone. Resolves true on confirm. */
export function confirmDialog({ title, message, confirmLabel = "Delete", danger = true }) {
  return new Promise((resolve) => {
    const dlg = document.createElement("dialog");
    dlg.className = "modal-dialog confirm-dialog";
    dlg.setAttribute("aria-labelledby", "confirm-title");
    dlg.innerHTML = `
      <div class="modal-header"><h2 id="confirm-title"></h2></div>
      <div class="modal-body"><p class="confirm-message"></p></div>
      <div class="modal-footer">
        <button type="button" class="btn btn-secondary" data-act="cancel">Cancel</button>
        <button type="button" class="btn ${danger ? "btn-danger" : "btn-primary"}" data-act="ok"></button>
      </div>`;
    dlg.querySelector("#confirm-title").textContent = title;
    dlg.querySelector(".confirm-message").textContent = message;
    dlg.querySelector('[data-act="ok"]').textContent = confirmLabel;
    let result = false;
    dlg.addEventListener("click", (ev) => {
      const act = ev.target.closest?.("[data-act]")?.dataset.act;
      if (act === "ok") {
        result = true;
        dlg.close();
      } else if (act === "cancel") {
        dlg.close();
      }
    });
    dlg.addEventListener("close", () => {
      dlg.remove();
      resolve(result);
    });
    document.body.appendChild(dlg);
    dlg.showModal();
    dlg.querySelector('[data-act="cancel"]').focus();
  });
}
