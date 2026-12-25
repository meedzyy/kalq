// Pure helpers for the Model tab: geometry, auto-layout and Mermaid export. No DOM access.

export const CARD_W = 244;
export const HEAD_H = 54;
export const ROW_H = 24;
export const PAD_Y = 6;
export const MAX_ROWS = 9; // more columns than this collapse to MAX_ROWS - 1 + "+N more"

/** Columns in display order: key-looking and linked columns first, then the rest as stored. */
export function orderColumns(table, linked) {
  const keyed = [];
  const rest = [];
  for (const c of table.columns) (c.is_key_guess || linked.has(c.name) ? keyed : rest).push(c);
  return keyed.concat(rest);
}

/** Visible rows for a card: `{cols, more}`; `more` is the hidden-column count. */
export function visibleColumns(table, linked, expanded) {
  const all = orderColumns(table, linked);
  if (expanded || all.length <= MAX_ROWS) return { cols: all, more: 0, total: all.length };
  const keep = MAX_ROWS - 1;
  // Linked columns must always stay visible so relationship lines attach to a real row.
  const cols = all.slice(0, keep);
  for (const c of all.slice(keep)) if (linked.has(c.name)) cols.push(c);
  return { cols, more: all.length - cols.length, total: all.length };
}

export function cardHeight(vis) {
  return HEAD_H + PAD_Y + vis.cols.length * ROW_H + (vis.more ? ROW_H : 0) + PAD_Y + 2;
}

/**
 * Anchor for one end of a relationship: `{x, y, s}` where `s` is +1 when the line leaves the
 * right edge of the card and -1 when it leaves the left edge.
 */
export function anchors(a, b) {
  const ax = a.x + CARD_W / 2;
  const bx = b.x + CARD_W / 2;
  const apart = Math.abs(ax - bx) >= CARD_W + 36;
  let sa;
  let sb;
  if (apart) {
    sa = ax < bx ? 1 : -1;
    sb = -sa;
  } else {
    sa = sb = ax <= bx ? 1 : -1; // overlapping columns: both leave on the same side and loop
  }
  return {
    a: { x: a.x + (sa > 0 ? CARD_W : 0), y: a.y, s: sa },
    b: { x: b.x + (sb > 0 ? CARD_W : 0), y: b.y, s: sb },
    loop: !apart,
  };
}

/** Cubic path between two anchors plus geometry for markers. */
export function curve(p, q, loop) {
  const dx = Math.abs(q.x - p.x);
  const d = loop ? 56 + Math.abs(q.y - p.y) * 0.18 : Math.min(240, Math.max(52, dx * 0.5));
  const c1 = { x: p.x + p.s * d, y: p.y };
  const c2 = { x: q.x + q.s * d, y: q.y };
  const mid = {
    x: (p.x + 3 * c1.x + 3 * c2.x + q.x) / 8,
    y: (p.y + 3 * c1.y + 3 * c2.y + q.y) / 8,
  };
  const tx = 0.75 * (c1.x - p.x + 2 * (c2.x - c1.x) + (q.x - c2.x));
  const ty = 0.75 * (c1.y - p.y + 2 * (c2.y - c1.y) + (q.y - c2.y));
  return {
    d: `M${p.x} ${p.y}C${c1.x} ${c1.y} ${c2.x} ${c2.y} ${q.x} ${q.y}`,
    mid,
    angle: Math.atan2(ty, tx),
  };
}

/** Crow's foot ("many") at an anchor, as path data. The line leaves the card toward `s`. */
export function manyMark(p) {
  const x = p.x;
  const y = p.y;
  const e = x + p.s * 13;
  return `M${e} ${y}L${x} ${y - 6.5}M${e} ${y}L${x} ${y}M${e} ${y}L${x} ${y + 6.5}`;
}

/** Double bar ("exactly one") at an anchor. */
export function oneMark(p) {
  const b1 = p.x + p.s * 8;
  const b2 = p.x + p.s * 13;
  return `M${b1} ${p.y - 5.5}V${p.y + 5.5}M${b2} ${p.y - 5.5}V${p.y + 5.5}`;
}

export function arrowPoints(cx, cy, angle, size = 1) {
  const pts = [
    [5.5, 0],
    [-4, -5],
    [-4, 5],
  ].map(([x, y]) => {
    const rx = (x * Math.cos(angle) - y * Math.sin(angle)) * size;
    const ry = (x * Math.sin(angle) + y * Math.cos(angle)) * size;
    return `${(cx + rx).toFixed(1)},${(cy + ry).toFixed(1)}`;
  });
  return pts.join(" ");
}

// ------------------------------------------------------------------ auto-layout

const COL_GAP = 150;
const ROW_GAP = 36;
const BLOCK_GAP = 120;

/**
 * Layered layout: facts (tables that only point at others) go in the centre column, their
 * dimensions are split left/right by distance, and each column is ordered by barycentre to cut
 * crossings (Sugiyama-lite). Disconnected tables are packed in a grid below.
 * @param {{name:string,h:number}[]} nodes
 * @param {{from:string,to:string}[]} edges
 * @returns {Record<string,{x:number,y:number}>}
 */
export function autoLayout(nodes, edges) {
  const byName = new Map(nodes.map((n) => [n.name, n]));
  const adj = new Map(nodes.map((n) => [n.name, new Set()]));
  const outDeg = new Map();
  const inDeg = new Map();
  for (const e of edges) {
    if (!byName.has(e.from) || !byName.has(e.to) || e.from === e.to) continue;
    adj.get(e.from).add(e.to);
    adj.get(e.to).add(e.from);
    outDeg.set(e.from, (outDeg.get(e.from) || 0) + 1);
    inDeg.set(e.to, (inDeg.get(e.to) || 0) + 1);
  }
  // Components.
  const seen = new Set();
  const comps = [];
  const isolated = [];
  for (const n of nodes) {
    if (seen.has(n.name)) continue;
    const comp = [];
    const stack = [n.name];
    seen.add(n.name);
    while (stack.length) {
      const cur = stack.pop();
      comp.push(cur);
      for (const nb of adj.get(cur)) if (!seen.has(nb)) (seen.add(nb), stack.push(nb));
    }
    (comp.length === 1 ? isolated : comps).push(comp);
  }
  comps.sort((a, b) => b.length - a.length);

  const pos = {};
  const blocks = [];
  for (const comp of comps) blocks.push(layoutComponent(comp, byName, adj, outDeg, inDeg));

  // Shelf-pack component blocks.
  const maxRowW = Math.max(1800, Math.sqrt(blocks.reduce((s, b) => s + b.w * b.h, 0)) * 1.8);
  let x = 0;
  let y = 0;
  let rowH = 0;
  for (const b of blocks) {
    if (x > 0 && x + b.w > maxRowW) {
      x = 0;
      y += rowH + BLOCK_GAP;
      rowH = 0;
    }
    for (const [name, p] of Object.entries(b.pos)) pos[name] = { x: x + p.x, y: y + p.y };
    x += b.w + BLOCK_GAP;
    rowH = Math.max(rowH, b.h);
  }
  // Isolated tables: grid.
  if (isolated.length) {
    const startY = blocks.length ? y + rowH + BLOCK_GAP : 0;
    const cols = Math.max(1, Math.min(6, Math.ceil(Math.sqrt(isolated.length * 1.4))));
    const heights = [];
    isolated.forEach(([name], i) => {
      const r = Math.floor(i / cols);
      heights[r] = Math.max(heights[r] || 0, byName.get(name).h);
    });
    const rowTop = [];
    let acc = startY;
    for (let r = 0; r < heights.length; r++) {
      rowTop[r] = acc;
      acc += heights[r] + ROW_GAP + 10;
    }
    isolated.forEach(([name], i) => {
      pos[name] = { x: (i % cols) * (CARD_W + 60), y: rowTop[Math.floor(i / cols)] };
    });
  }
  return pos;
}

function layoutComponent(comp, byName, adj, outDeg, inDeg) {
  // Roots: facts (only outgoing); fall back to the most connected table.
  let roots = comp.filter((n) => (outDeg.get(n) || 0) > 0 && !(inDeg.get(n) || 0));
  if (!roots.length) {
    const top = comp.reduce((a, b) => (adj.get(b).size > adj.get(a).size ? b : a));
    roots = [top];
  }
  const dist = new Map();
  let frontier = roots.slice();
  roots.forEach((r) => dist.set(r, 0));
  while (frontier.length) {
    const next = [];
    for (const n of frontier) {
      for (const nb of adj.get(n)) {
        if (!dist.has(nb)) {
          dist.set(nb, dist.get(n) + 1);
          next.push(nb);
        }
      }
    }
    frontier = next;
  }
  // Assign columns: layer 0 centre; deeper layers alternate sides, balancing heights.
  const col = new Map();
  const sideLoad = { "-1": 0, 1: 0 };
  const byLayer = new Map();
  for (const n of comp) {
    const l = dist.get(n) ?? 0;
    if (!byLayer.has(l)) byLayer.set(l, []);
    byLayer.get(l).push(n);
  }
  const layers = [...byLayer.keys()].sort((a, b) => a - b);
  for (const l of layers) {
    const members = byLayer.get(l).sort((a, b) => byName.get(b).h - byName.get(a).h);
    if (l === 0) {
      members.forEach((n) => col.set(n, 0));
      continue;
    }
    for (const n of members) {
      // Prefer the side where the neighbours closer to the root already sit.
      let vote = 0;
      for (const nb of adj.get(n)) if (dist.get(nb) === l - 1 && col.has(nb) && col.get(nb) !== 0) vote += Math.sign(col.get(nb));
      let side = vote !== 0 ? Math.sign(vote) : sideLoad[-1] <= sideLoad[1] ? -1 : 1;
      if (vote !== 0 && Math.abs(sideLoad[side]) > Math.abs(sideLoad[-side]) * 2 + 800) side = -side;
      col.set(n, side * l);
      sideLoad[side] += byName.get(n).h + ROW_GAP;
    }
  }
  const colIdx = [...new Set(col.values())].sort((a, b) => a - b);
  const columns = new Map(colIdx.map((c) => [c, comp.filter((n) => col.get(n) === c)]));
  // Barycentre ordering sweeps.
  const order = new Map();
  const place = () => {
    for (const [, members] of columns) members.forEach((n, i) => order.set(n, i));
  };
  place();
  const yOf = new Map();
  const stackY = () => {
    for (const [, members] of columns) {
      let y = 0;
      for (const n of members) {
        yOf.set(n, y);
        y += byName.get(n).h + ROW_GAP;
      }
    }
  };
  stackY();
  for (let sweep = 0; sweep < 4; sweep++) {
    const seq = sweep % 2 === 0 ? colIdx : colIdx.slice().reverse();
    for (const c of seq) {
      const members = columns.get(c);
      const bary = new Map();
      for (const n of members) {
        const ys = [...adj.get(n)].filter((nb) => col.get(nb) !== c).map((nb) => yOf.get(nb) + byName.get(nb).h / 2);
        bary.set(n, ys.length ? ys.reduce((a, b) => a + b, 0) / ys.length : yOf.get(n) + byName.get(n).h / 2);
      }
      members.sort((a, b) => bary.get(a) - bary.get(b));
      let y = 0;
      for (const n of members) {
        yOf.set(n, y);
        y += byName.get(n).h + ROW_GAP;
      }
    }
  }
  // Split very tall columns into balanced sub-columns so big models stay roughly landscape.
  const area = comp.reduce((t, n) => t + (byName.get(n).h + ROW_GAP) * (CARD_W + COL_GAP), 0);
  const maxH = Math.max(1200, Math.sqrt(area) * 0.95);
  const chunks = new Map(); // column index -> array of member arrays (nearest the centre first)
  for (const [c, members] of columns) {
    const total = members.reduce((t, n) => t + byName.get(n).h + ROW_GAP, 0);
    const k = Math.max(1, Math.ceil(total / maxH));
    const per = total / k;
    const parts = [];
    let cur = [];
    let acc = 0;
    for (const n of members) {
      cur.push(n);
      acc += byName.get(n).h + ROW_GAP;
      if (acc >= per && parts.length < k - 1) (parts.push(cur), (cur = []), (acc = 0));
    }
    if (cur.length) parts.push(cur);
    chunks.set(c, c < 0 ? parts.reverse() : parts);
  }
  // Slots: centre column first, then outwards on each side.
  const slotOf = new Map();
  let slot = 0;
  const centre = chunks.get(0) || [];
  centre.forEach((part, j) => slotOf.set(`0:${j}`, slot + j));
  slot += centre.length;
  const rights = colIdx.filter((c) => c > 0);
  for (const c of rights) chunks.get(c).forEach((_, j) => slotOf.set(`${c}:${j}`, slot++));
  let lslot = -1;
  for (const c of colIdx.filter((c) => c < 0).reverse()) {
    const parts = chunks.get(c); // nearest-centre first
    parts.forEach((_, j) => slotOf.set(`${c}:${j}`, lslot--));
  }
  const slots = [...slotOf.values()];
  const minSlot = Math.min(...slots);
  const maxSlot = Math.max(...slots);
  const pos = {};
  let totalH = 0;
  const colBlocks = [];
  for (const [c, parts] of chunks) {
    parts.forEach((part, j) => {
      const h = part.reduce((t, n) => t + byName.get(n).h + ROW_GAP, 0) - ROW_GAP;
      totalH = Math.max(totalH, h);
      colBlocks.push({ c, j, part, h });
    });
  }
  for (const blk of colBlocks) {
    const sl = slotOf.get(`${blk.c}:${blk.j}`);
    let y = (totalH - blk.h) / 2;
    for (const n of blk.part) {
      pos[n] = { x: (sl - minSlot) * (CARD_W + COL_GAP), y: Math.round(y) };
      y += byName.get(n).h + ROW_GAP;
    }
  }
  return { pos, w: (maxSlot - minSlot + 1) * CARD_W + (maxSlot - minSlot) * COL_GAP, h: totalH };
}

/** Grid positions used when nothing is related yet. */
export function gridLayout(nodes) {
  return autoLayout(nodes, []);
}

// ------------------------------------------------------------------ Mermaid

const MERMAID_ID = /^[A-Za-z_][A-Za-z0-9_-]*$/;
const mid = (s) => (MERMAID_ID.test(s) ? s : `"${s.replace(/"/g, "'")}"`);
const mword = (s) => s.replace(/[^A-Za-z0-9_]+/g, "_").replace(/^_+|_+$/g, "") || "col";

/** Mermaid `erDiagram` text for the model. */
export function toMermaid(model) {
  const lines = ["erDiagram"];
  const pk = new Map();
  const fk = new Map();
  for (const r of model.relationships) {
    (pk.get(r.to.table) || pk.set(r.to.table, new Set()).get(r.to.table)).add(r.to.column);
    (fk.get(r.from.table) || fk.set(r.from.table, new Set()).get(r.from.table)).add(r.from.column);
  }
  for (const t of model.tables) {
    const keys = t.columns.filter((c) => pk.get(t.name)?.has(c.name) || fk.get(t.name)?.has(c.name));
    if (!keys.length) continue;
    lines.push(`  ${mid(t.name)} {`);
    for (const c of keys) {
      const tag = pk.get(t.name)?.has(c.name) ? "PK" : "FK";
      lines.push(`    ${mword((c.type || "text").toLowerCase().split("(")[0])} ${mword(c.name)} ${tag}`);
    }
    lines.push("  }");
  }
  const glyph = { many_to_one: "}o", one_to_one: "||", many_to_many: "}o" };
  const right = { many_to_one: "||", one_to_one: "||", many_to_many: "o{" };
  for (const r of model.relationships) {
    const link = r.active === false ? ".." : "--";
    lines.push(
      `  ${mid(r.from.table)} ${glyph[r.cardinality] || "}o"}${link}${right[r.cardinality] || "||"} ${mid(r.to.table)} : "${r.from.column.replace(/"/g, "'")}"`,
    );
  }
  return lines.join("\n") + "\n";
}
