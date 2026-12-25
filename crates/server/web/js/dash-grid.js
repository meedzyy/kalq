// 12-column grid canvas: layout maths plus pointer-driven drag/resize with snap-to-grid.
// No library; pointer events only. Collisions push tiles down, then everything compacts upward.

export const ROW_H = 80;
export const GAP = 12;
export const MIN_W = 1;
export const MIN_H = 1;

const hits = (a, b) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;

/** Vertical compaction. `fixedId` (the tile being moved) keeps its spot; others flow around it. */
export function compact(tiles, fixedId) {
  const fixed = tiles.find((t) => t.id === fixedId);
  const rest = tiles.filter((t) => t !== fixed).sort((a, b) => a.y - b.y || a.x - b.x);
  const placed = fixed ? [fixed] : [];
  for (const t of rest) {
    while (t.y > 0 && !placed.some((p) => hits({ ...t, y: t.y - 1 }, p))) t.y -= 1;
    while (placed.some((p) => hits(t, p))) t.y += 1;
    placed.push(t);
  }
  return tiles;
}

export function nextFreeSpot(tiles, w, h, cols) {
  for (let y = 0; y < 500; y++) {
    for (let x = 0; x + w <= cols; x++) {
      if (!tiles.some((t) => hits({ x, y, w, h }, t))) return { x, y };
    }
  }
  return { x: 0, y: 0 };
}

export class GridCanvas {
  /**
   * @param {HTMLElement} el   positioned container
   * @param {{cols:()=>number, getTiles:()=>object[], onCommit:(tiles)=>void, isEditing:()=>boolean, elFor:(id)=>HTMLElement}} api
   */
  constructor(el, api) {
    this.el = el;
    this.api = api;
    this.ghost = document.createElement("div");
    this.ghost.className = "dgrid-ghost";
    this.ghost.hidden = true;
    this.drag = null;
    el.addEventListener("pointerdown", (ev) => this._down(ev));
    el.addEventListener("keydown", (ev) => this._key(ev));
  }

  get cols() {
    return this.api.cols();
  }

  metrics() {
    const w = this.el.clientWidth;
    const cols = this.cols;
    return { colW: (w - GAP * (cols - 1)) / cols, stack: w < 640 };
  }

  rect(t) {
    const { colW } = this.metrics();
    return {
      left: t.x * (colW + GAP),
      top: t.y * (ROW_H + GAP),
      width: t.w * colW + (t.w - 1) * GAP,
      height: t.h * ROW_H + (t.h - 1) * GAP,
    };
  }

  /** Position every tile element; sets container height. */
  apply(tiles = this.api.getTiles(), skipId = null) {
    const { stack } = this.metrics();
    this.el.classList.toggle("stack", stack);
    let bottom = 0;
    for (const t of tiles) {
      const node = this.api.elFor(t.id);
      if (!node) continue;
      bottom = Math.max(bottom, t.y + t.h);
      if (stack) {
        node.style.cssText = `min-height:${t.h * ROW_H + (t.h - 1) * GAP}px`;
        continue;
      }
      if (t.id === skipId) continue;
      const r = this.rect(t);
      node.style.left = `${r.left}px`;
      node.style.top = `${r.top}px`;
      node.style.width = `${r.width}px`;
      node.style.height = `${r.height}px`;
    }
    if (!stack) this.el.style.height = `${Math.max(bottom, 1) * (ROW_H + GAP) - GAP + (this.api.isEditing() ? ROW_H : 0)}px`;
    else this.el.style.height = "";
  }

  _down(ev) {
    if (!this.api.isEditing() || ev.button !== 0) return;
    const handle = ev.target.closest("[data-grab]");
    if (!handle) return;
    const node = handle.closest(".dtile");
    if (!node) return;
    if (ev.target.closest("button, input, select, a")) return;
    const id = node.dataset.id;
    const tiles = this.api.getTiles();
    const t = tiles.find((x) => x.id === id);
    if (!t) return;
    ev.preventDefault();
    this.drag = {
      id,
      mode: handle.dataset.grab, // move | e | s | se
      px: ev.clientX,
      py: ev.clientY,
      orig: { ...t },
      start: this.rect(t),
      node,
      pointer: ev.pointerId,
      sim: tiles.map((x) => ({ ...x })),
      moved: false,
    };
    node.setPointerCapture?.(ev.pointerId);
    node.classList.add("dragging");
    this.el.classList.add("is-dragging");
    this.el.appendChild(this.ghost);
    const move = (e) => this._move(e);
    const up = (e) => {
      node.removeEventListener("pointermove", move);
      node.removeEventListener("pointerup", up);
      node.removeEventListener("pointercancel", up);
      this._up(e);
    };
    node.addEventListener("pointermove", move);
    node.addEventListener("pointerup", up);
    node.addEventListener("pointercancel", up);
  }

  _move(ev) {
    const d = this.drag;
    if (!d || ev.pointerId !== d.pointer) return;
    const dx = ev.clientX - d.px;
    const dy = ev.clientY - d.py;
    if (!d.moved && Math.abs(dx) + Math.abs(dy) < 3) return;
    d.moved = true;
    const { colW } = this.metrics();
    const stepX = colW + GAP;
    const stepY = ROW_H + GAP;
    const cols = this.cols;
    const sim = d.sim.map((x) => ({ ...x }));
    const t = sim.find((x) => x.id === d.id);
    const node = d.node;
    if (d.mode === "move") {
      node.style.left = `${d.start.left + dx}px`;
      node.style.top = `${d.start.top + dy}px`;
      t.x = Math.max(0, Math.min(cols - t.w, Math.round((d.start.left + dx) / stepX)));
      t.y = Math.max(0, Math.round((d.start.top + dy) / stepY));
    } else {
      let width = d.start.width;
      let height = d.start.height;
      if (d.mode.includes("e")) width = Math.max(colW * 0.5, d.start.width + dx);
      if (d.mode.includes("s")) height = Math.max(ROW_H * 0.5, d.start.height + dy);
      node.style.width = `${width}px`;
      node.style.height = `${height}px`;
      t.w = Math.max(MIN_W, Math.min(cols - t.x, Math.round((width + GAP) / stepX)));
      t.h = Math.max(MIN_H, Math.round((height + GAP) / stepY));
    }
    compact(sim, d.id);
    d.result = sim;
    const g = this.rect(t);
    this.ghost.hidden = false;
    this.ghost.style.cssText = `left:${g.left}px;top:${g.top}px;width:${g.width}px;height:${g.height}px`;
    this.apply(sim, d.id);
  }

  _up() {
    const d = this.drag;
    if (!d) return;
    this.drag = null;
    d.node.classList.remove("dragging");
    this.el.classList.remove("is-dragging");
    this.ghost.hidden = true;
    this.ghost.remove();
    if (d.moved && d.result) {
      this.api.onCommit(d.result);
    } else {
      this.apply();
    }
  }

  _key(ev) {
    if (!this.api.isEditing()) return;
    const node = ev.target.closest?.(".dtile");
    if (!node || ev.target !== node) return;
    const arrows = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
    const dir = arrows[ev.key];
    if (!dir) return;
    ev.preventDefault();
    const sim = this.api.getTiles().map((x) => ({ ...x }));
    const t = sim.find((x) => x.id === node.dataset.id);
    if (!t) return;
    if (ev.shiftKey) {
      t.w = Math.max(MIN_W, Math.min(this.cols - t.x, t.w + dir[0]));
      t.h = Math.max(MIN_H, t.h + dir[1]);
    } else {
      t.x = Math.max(0, Math.min(this.cols - t.w, t.x + dir[0]));
      t.y = Math.max(0, t.y + dir[1]);
    }
    compact(sim, t.id);
    this.api.onCommit(sim);
    this.api.elFor(t.id)?.focus();
  }
}
