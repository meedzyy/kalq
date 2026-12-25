// Keyboard shortcut overlay and first-run onboarding.

import { MOD } from "./palette.js";

export const SHORTCUTS = [
  {
    group: "General",
    items: [
      [`${MOD}+K`, "Open the command palette"],
      [`${MOD}+Shift+F`, "Open the function browser"],
      ["?", "Show this shortcut list"],
      [`${MOD}+Z`, "Undo the last delete (while the Undo toast is visible)"],
      ["Esc", "Close menus and dialogs"],
    ],
  },
  {
    group: "Navigate",
    items: [
      ["Alt+1", "Table"],
      ["Alt+2", "Notebook"],
      ["Alt+3", "Chart builder"],
      ["Alt+4", "Dashboard"],
    ],
  },
  {
    group: "Table and formulas",
    items: [
      ["Arrow keys", "Move between cells"],
      ["Enter", "Show the selected cell in the formula bar"],
      ["Enter", "Run the formula while the formula bar is focused"],
      ["Tab / Enter", "Accept the highlighted autocomplete suggestion"],
      ["Arrow keys / Esc", "Move through or close the suggestions"],
    ],
  },
  {
    group: "Notebook",
    items: [[`${MOD}+Enter`, "Run the current cell"]],
  },
];

let helpDlg = null;

export function showShortcuts() {
  if (helpDlg?.open) {
    helpDlg.close();
    return;
  }
  const dlg = document.createElement("dialog");
  dlg.className = "modal-dialog help-dialog";
  dlg.setAttribute("aria-labelledby", "help-title");
  const head = document.createElement("div");
  head.className = "modal-header";
  head.innerHTML = `<h2 id="help-title">Keyboard shortcuts</h2>`;
  const close = document.createElement("button");
  close.type = "button";
  close.className = "btn btn-ghost btn-sm";
  close.setAttribute("aria-label", "Close shortcuts");
  close.textContent = "✕";
  close.addEventListener("click", () => dlg.close());
  head.appendChild(close);
  const body = document.createElement("div");
  body.className = "modal-body help-body";
  for (const sec of SHORTCUTS) {
    const h = document.createElement("h3");
    h.textContent = sec.group;
    const dl = document.createElement("dl");
    for (const [keys, desc] of sec.items) {
      const dt = document.createElement("dt");
      for (const k of keys.split("+")) {
        const kbd = document.createElement("kbd");
        kbd.textContent = k;
        dt.appendChild(kbd);
      }
      const dd = document.createElement("dd");
      dd.textContent = desc;
      dl.append(dt, dd);
    }
    body.append(h, dl);
  }
  dlg.append(head, body);
  dlg.addEventListener("click", (ev) => {
    if (ev.target === dlg) dlg.close();
  });
  dlg.addEventListener("close", () => {
    dlg.remove();
    helpDlg = null;
  });
  document.body.appendChild(dlg);
  helpDlg = dlg;
  dlg.showModal();
}

const TOUR = [
  ["table", "Table", "Browse, sort and filter rows. Type a formula such as =SUM(T[col]) in the formula bar."],
  ["notebook", "Notebook", "Run SQL, formula, Python or JS cells against your tables."],
  ["charts", "Chart builder", "Pick fields, choose a mark, and save charts."],
  ["dashboard", "Dashboard", "All saved charts together. Export as HTML or a reproducible bundle."],
];

/** First-run welcome: sample data, import, and a four-tab tour. */
export function renderOnboarding(mount, { onSample, onImport, onTab }) {
  mount.innerHTML = "";
  const wrap = document.createElement("div");
  wrap.className = "onboarding";
  wrap.innerHTML = `
    <div class="onboarding-hero">
      <h2>Welcome to Kalq Studio</h2>
      <p>Import a file or load sample data to explore, calculate and chart it. Everything stays on your machine.</p>
      <div class="onboarding-actions">
        <button type="button" class="btn btn-primary btn-lg" id="onboard-sample">Try sample data</button>
        <button type="button" class="btn btn-secondary btn-lg" id="onboard-import">Import a file</button>
      </div>
      <p class="onboarding-hint">Press <kbd>${MOD}</kbd><kbd>K</kbd> for the command palette or <kbd>?</kbd> for shortcuts.</p>
    </div>
    <ol class="tour" aria-label="Quick tour of the four tabs"></ol>`;
  const tour = wrap.querySelector(".tour");
  TOUR.forEach(([tab, title, desc], i) => {
    const li = document.createElement("li");
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "tour-card";
    btn.dataset.tab = tab;
    btn.innerHTML = `<span class="tour-step"></span><span class="tour-title"></span><span class="tour-desc"></span>`;
    btn.children[0].textContent = String(i + 1);
    btn.children[1].textContent = title;
    btn.children[2].textContent = desc;
    btn.addEventListener("click", () => onTab(tab));
    li.appendChild(btn);
    tour.appendChild(li);
  });
  wrap.querySelector("#onboard-sample").addEventListener("click", onSample);
  wrap.querySelector("#onboard-import").addEventListener("click", onImport);
  mount.appendChild(wrap);
}
