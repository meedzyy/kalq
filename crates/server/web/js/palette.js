// Command palette (Cmd/Ctrl+K): fuzzy-searchable actions.

export const IS_MAC = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform || "");
export const MOD = IS_MAC ? "⌘" : "Ctrl";

/** Subsequence fuzzy score; -1 when `query` does not match. Higher is better. */
export function fuzzyScore(query, text) {
  const q = query.toLowerCase().replace(/\s+/g, "");
  const t = text.toLowerCase();
  if (!q) return 0;
  let ti = 0;
  let score = 0;
  let streak = 0;
  for (const ch of q) {
    const found = t.indexOf(ch, ti);
    if (found < 0) return -1;
    const wordStart = found === 0 || /[\s_\-:/]/.test(t[found - 1]);
    streak = found === ti ? streak + 1 : 0;
    score += 1 + streak * 2 + (wordStart ? 6 : 0) - Math.min(found - ti, 6) * 0.2;
    ti = found + 1;
  }
  if (t.startsWith(q)) score += 10;
  return score;
}

export class CommandPalette {
  /** @param {() => Array<{id:string,label:string,group?:string,hint?:string,keywords?:string,run:()=>void}>} getActions */
  constructor(getActions) {
    this.getActions = getActions;
    this.dlg = null;
    this.items = [];
    this.index = 0;
  }

  get isOpen() {
    return !!this.dlg?.open;
  }

  toggle() {
    if (this.isOpen) this.close();
    else this.open();
  }

  open() {
    if (this.isOpen) return;
    const dlg = document.createElement("dialog");
    dlg.className = "palette";
    dlg.setAttribute("aria-label", "Command palette");
    dlg.innerHTML = `
      <div class="palette-search">
        <input type="text" class="palette-input" role="combobox" aria-expanded="true"
          aria-controls="palette-list" aria-autocomplete="list" spellcheck="false" autocomplete="off"
          placeholder="Type a command or search tables…" aria-label="Command">
      </div>
      <ul id="palette-list" class="palette-list" role="listbox" aria-label="Commands"></ul>
      <div class="palette-foot"><span><kbd>↑</kbd><kbd>↓</kbd> navigate</span><span><kbd>↵</kbd> run</span><span><kbd>esc</kbd> close</span></div>`;
    document.body.appendChild(dlg);
    this.dlg = dlg;
    this.input = dlg.querySelector(".palette-input");
    this.list = dlg.querySelector(".palette-list");
    this.all = this.getActions();
    this.input.addEventListener("input", () => this.filter(this.input.value));
    this.input.addEventListener("keydown", (ev) => this.onKey(ev));
    dlg.addEventListener("click", (ev) => {
      if (ev.target === dlg) this.close();
      const li = ev.target.closest?.("li[data-i]");
      if (li) this.run(Number(li.dataset.i));
    });
    dlg.addEventListener("close", () => {
      dlg.remove();
      this.dlg = null;
    });
    this.filter("");
    dlg.showModal();
    this.input.focus();
  }

  close() {
    if (this.dlg?.open) this.dlg.close();
  }

  filter(q) {
    const query = q.trim();
    this.items = this.all
      .map((a) => ({ a, s: fuzzyScore(query, `${a.label} ${a.keywords || ""} ${a.group || ""}`) }))
      .filter((x) => x.s >= 0)
      .sort((x, y) => (query ? y.s - x.s : 0))
      .map((x) => x.a);
    this.index = 0;
    this.render();
  }

  render() {
    this.list.innerHTML = "";
    if (!this.items.length) {
      const li = document.createElement("li");
      li.className = "palette-empty";
      li.textContent = "No matching commands";
      this.list.appendChild(li);
      this.input.removeAttribute("aria-activedescendant");
      return;
    }
    let lastGroup = null;
    this.items.forEach((a, i) => {
      if (a.group && a.group !== lastGroup && !this.input.value.trim()) {
        const g = document.createElement("li");
        g.className = "palette-group";
        g.setAttribute("role", "presentation");
        g.textContent = a.group;
        this.list.appendChild(g);
      }
      lastGroup = a.group;
      const li = document.createElement("li");
      li.id = `palette-opt-${i}`;
      li.dataset.i = String(i);
      li.setAttribute("role", "option");
      li.className = "palette-item";
      li.setAttribute("aria-selected", i === this.index ? "true" : "false");
      const label = document.createElement("span");
      label.className = "palette-label";
      label.textContent = a.label;
      li.appendChild(label);
      if (a.hint) {
        const hint = document.createElement("kbd");
        hint.className = "palette-hint";
        hint.textContent = a.hint;
        li.appendChild(hint);
      }
      this.list.appendChild(li);
    });
    this.input.setAttribute("aria-activedescendant", `palette-opt-${this.index}`);
  }

  move(delta) {
    if (!this.items.length) return;
    this.index = (this.index + delta + this.items.length) % this.items.length;
    this.list.querySelectorAll("li[role=option]").forEach((li) => {
      const on = Number(li.dataset.i) === this.index;
      li.setAttribute("aria-selected", on ? "true" : "false");
      if (on) li.scrollIntoView({ block: "nearest" });
    });
    this.input.setAttribute("aria-activedescendant", `palette-opt-${this.index}`);
  }

  onKey(ev) {
    if (ev.key === "ArrowDown") {
      ev.preventDefault();
      this.move(1);
    } else if (ev.key === "ArrowUp") {
      ev.preventDefault();
      this.move(-1);
    } else if (ev.key === "Enter") {
      ev.preventDefault();
      this.run(this.index);
    }
  }

  run(i) {
    const a = this.items[i];
    if (!a) return;
    this.close();
    // Let the dialog release focus before the action moves it elsewhere.
    setTimeout(() => a.run(), 0);
  }
}
