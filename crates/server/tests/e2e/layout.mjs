#!/usr/bin/env node
// Layout check for Kalq Studio on phone, tablet and desktop (made reusable). Starts `kalq-studio` on 127.0.0.1 (--no-open) over a synthetic project in a temp
// folder, opens all nine views in light and dark at each size, saves a screenshot per view and
// scans the page for layout defects. Exits 1 if a hard check fails.
//
//   node layout.mjs [--out DIR] [--sizes 390x844,820x1180,1440x960] [--themes light,dark]
//
// Environment: KALQ_STUDIO (binary; default <repo>/target/debug/kalq-studio or
// $CARGO_TARGET_DIR/debug/kalq-studio), CHROMIUM (browser executable; default Playwright's),
// PLAYWRIGHT (path to playwright's index.mjs when it is not installed in this folder).
//
// Hard checks (all sizes below 1000 px wide):
//   - no horizontal overflow of the page;
//   - every view tab switches with a real click (nothing on top of it);
//   - at drawer widths (<= 960 px) the sidebar opens from #nav-toggle with a real click and a
//     table in it can be chosen with a real click;
//   - no two visible controls overlap (controls clipped away by a scroll box do not count);
//   - phone (< 500 px): primary controls (PRIMARY below) are at least 44 x 44 px;
//   - tablet (500-999 px): the Model tab is not clipped, the chart preview is at least 320 px
//     wide, and the Clean grid does not sit under the Applied-steps pane.
// Everything else (all small controls, clipped text, low contrast) is reported, not failed.
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, "../../../..");
const { chromium } = await import(process.env.PLAYWRIGHT || "playwright");

const arg = (name, def) => {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 ? process.argv[i + 1] : def;
};
const OUT = path.resolve(arg("out", path.join(__dirname, "screenshots", "layout")));
const SIZES = arg("sizes", "390x844,820x1180,1440x960").split(",").map((s) => s.split("x").map(Number));
const THEMES = arg("themes", "light,dark").split(",");
const STUDIO =
  process.env.KALQ_STUDIO ||
  path.join(process.env.CARGO_TARGET_DIR || path.join(repoRoot, "target"), "debug", "kalq-studio");
if (!fs.existsSync(STUDIO)) throw new Error(`kalq-studio not found at ${STUDIO}; build it or set KALQ_STUDIO`);
fs.mkdirSync(OUT, { recursive: true });

// Primary controls: the app chrome and each view's main toolbar, the ones a phone user needs to
// reach. Inline controls inside data (grid headers, chart wells, chips) are reported only.
const PRIMARY = [
  ".topbar button", ".topbar [role=tab]", ".sidebar .nav-item", ".sidebar .btn", ".sidebar .drop-zone",
  ".panel-toolbar .btn", ".formula-bar button", ".formula-bar input", ".sheet-toolbar .btn",
  ".cl-toolbar .btn", ".cl-tab", ".cbx-stage-head .btn", ".cbx-stage-head input", ".cbx-tab",
  ".cbx-pane-head button", ".dash2-toolbar .btn", ".dash2-toolbar button", ".modal-footer .btn",
  ".modal-header .btn", ".m-toolbar .btn",
].join(", ");

// ------------------------------------------------------------------ project + server
function makeProject() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "kalq-layout-"));
  fs.mkdirSync(path.join(dir, "data"));
  fs.writeFileSync(path.join(dir, "data/Sales.csv"), "Date,Product,Region,Units,Amount\n2026-01-03,Widget,East,2,40\n2026-01-04,Gadget,West,1,30\n2026-01-05,Widget,West,3,60\n2026-02-11,Gizmo,East,2,50\n2026-02-14,Gadget,East,1,30\n2026-03-01,Widget,East,1,20\n");
  fs.writeFileSync(path.join(dir, "data/Products.csv"), "Product,Category\nWidget,Tools\nGadget,Electronics\nGizmo,Tools\n");
  fs.writeFileSync(path.join(dir, "project.yaml"), "name: Sales\nversion: 1\ntables:\n- name: Sales\n  source:\n    path: data/Sales.csv\n  format: csv\n- name: Products\n  source:\n    path: data/Products.csv\n  format: csv\n");
  return dir;
}

function startServer(projectDir) {
  return new Promise((resolve, reject) => {
    const proc = spawn(STUDIO, ["--project", projectDir, "--port", "0", "--no-open"], { stdio: ["ignore", "pipe", "pipe"] });
    let out = "";
    const timer = setTimeout(() => reject(new Error("studio start timeout: " + out)), 30000);
    const onData = (d) => {
      out += d.toString();
      const m = out.match(/http:\/\/127\.0\.0\.1:\d+\/\?token=[a-f0-9]+/);
      if (m) {
        clearTimeout(timer);
        resolve({ proc, url: m[0] });
      }
    };
    proc.stdout.on("data", onData);
    proc.stderr.on("data", onData);
    proc.on("exit", (c) => reject(new Error(`studio exited ${c}: ${out}`)));
  });
}

async function stopServer(s) {
  if (!s || s.proc.exitCode !== null) return;
  const exited = new Promise((r) => s.proc.once("exit", r));
  s.proc.kill("SIGTERM");
  await Promise.race([exited, new Promise((r) => setTimeout(r, 5000))]);
  if (s.proc.exitCode === null) s.proc.kill("SIGKILL");
}

function api(srv) {
  const token = srv.url.match(/token=([a-f0-9]+)/)[1];
  const base = srv.url.split("/?")[0];
  return async (p, body, method = "POST") => {
    const r = await fetch(`${base}${p}`, { method, headers: { "x-kalq-token": token, "content-type": "application/json" }, body: body ? JSON.stringify(body) : undefined });
    return r.status;
  };
}
const redact = (s) => String(s).replace(/token=[a-f0-9]+/g, "token=<redacted>");

// ------------------------------------------------------------------ in-page scan
const SCAN = ({ phone, primarySel }) => {
  const W = innerWidth, H = innerHeight;
  const modal = document.querySelector("dialog[open]");
  // The part of el that is on screen: its box cut by every ancestor that clips (scroll boxes).
  const vis = (el) => {
    let r = el.getBoundingClientRect();
    if (r.width < 1 || r.height < 1) return null;
    const cs = getComputedStyle(el);
    if (cs.visibility === "hidden" || cs.display === "none" || +cs.opacity === 0) return null;
    if (el.closest("[hidden],[aria-hidden=true],dialog:not([open])")) return null;
    let x1 = r.left, y1 = r.top, x2 = r.right, y2 = r.bottom;
    for (let a = el.parentElement; a && a !== document.documentElement; a = a.parentElement) {
      const s = getComputedStyle(a);
      if (/(hidden|auto|scroll|clip)/.test(s.overflowX + s.overflowY)) {
        const c = a.getBoundingClientRect();
        x1 = Math.max(x1, c.left); y1 = Math.max(y1, c.top); x2 = Math.min(x2, c.right); y2 = Math.min(y2, c.bottom);
      }
      if (+s.opacity === 0) return null;
    }
    x1 = Math.max(x1, 0); y1 = Math.max(y1, 0); x2 = Math.min(x2, W); y2 = Math.min(y2, H);
    if (x2 - x1 < 1 || y2 - y1 < 1) return null;
    return { left: x1, top: y1, right: x2, bottom: y2, width: x2 - x1, height: y2 - y1, full: r };
  };
  const label = (el) => {
    const t = (el.getAttribute("aria-label") || el.textContent || el.getAttribute("placeholder") || el.title || el.value || "").trim().replace(/\s+/g, " ").slice(0, 40);
    const id = el.id ? "#" + el.id : "";
    const cls = typeof el.className === "string" && el.className ? "." + el.className.trim().split(/\s+/).slice(0, 2).join(".") : "";
    return `${el.tagName.toLowerCase()}${id}${cls} "${t}"`;
  };
  const out = { docOverflowX: document.documentElement.scrollWidth > W + 1 ? document.documentElement.scrollWidth : 0, cutOff: [], clipped: [], ellipsis: 0, overlaps: [], small: [], smallPrimary: [], lowContrast: [] };
  const ctrlSel = "button, a[href], input:not([type=hidden]), select, textarea, [role=tab], [role=button], [role=radio], [role=checkbox], summary";
  const scope = modal || document;
  const ctrls = [...scope.querySelectorAll(ctrlSel)].map((el) => [el, vis(el)]).filter(([, r]) => r);
  for (const [el, r] of ctrls) {
    const f = r.full;
    // cut off by the window (not by a scroll box the user can scroll)
    if (f.right > W + 1 || f.left < -1) {
      let inScroller = false;
      for (let a = el.parentElement; a; a = a.parentElement) {
        const s = getComputedStyle(a);
        if (/(auto|scroll)/.test(s.overflowX) && a.scrollWidth > a.clientWidth) { inScroller = true; break; }
      }
      if (!inScroller) out.cutOff.push(`${label(el)} x=${Math.round(f.left)}..${Math.round(f.right)}`);
    }
    if (phone && (f.width < 44 || f.height < 44)) {
      const s = `${label(el)} ${Math.round(f.width)}x${Math.round(f.height)}`;
      out.small.push(s);
      if (el.matches(primarySel)) out.smallPrimary.push(s);
    }
  }
  for (let i = 0; i < ctrls.length; i++) for (let j = i + 1; j < ctrls.length; j++) {
    const [a, ra] = ctrls[i], [b, rb] = ctrls[j];
    if (a.contains(b) || b.contains(a)) continue;
    const x1 = Math.max(ra.left, rb.left), x2 = Math.min(ra.right, rb.right), y1 = Math.max(ra.top, rb.top), y2 = Math.min(ra.bottom, rb.bottom);
    if (x2 - x1 > 4 && y2 - y1 > 4) {
      const hit = document.elementFromPoint((x1 + x2) / 2, (y1 + y2) / 2);
      if (hit && (a.contains(hit) || b.contains(hit))) out.overlaps.push(`${label(a)} <> ${label(b)} (${Math.round(x2 - x1)}x${Math.round(y2 - y1)})`);
    }
  }
  const lum = (c) => { const m = c.match(/[\d.]+/g); if (!m) return null; const [r, g, b, a = 1] = m.map(Number); const f = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }; return { L: 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b), a }; };
  const bgOf = (el) => { for (let e = el; e; e = e.parentElement) { const cs = getComputedStyle(e); if (cs.backgroundImage && cs.backgroundImage !== "none") return null; const l = lum(cs.backgroundColor); if (l && l.a > 0.9) return l; } return lum(getComputedStyle(document.body).backgroundColor) || { L: 1 }; };
  let seen = 0;
  for (const el of scope.querySelectorAll("*")) {
    if (["SCRIPT", "STYLE", "CANVAS", "SVG", "PATH", "OPTION"].includes(el.tagName.toUpperCase()) || el.closest("svg")) continue;
    if (![...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim())) continue;
    if (!vis(el)) continue;
    const cs = getComputedStyle(el);
    if (el.scrollWidth > el.clientWidth + 2 && el.clientWidth > 0 && /hidden|clip/.test(cs.overflowX)) {
      if (cs.textOverflow === "ellipsis") out.ellipsis++; else out.clipped.push(`${label(el)} ${el.scrollWidth}>${el.clientWidth}`);
    }
    if (seen++ > 1500) continue;
    const fg = lum(cs.color), bg = bgOf(el);
    if (!fg || !bg || fg.a < 0.5) continue;
    const ratio = (Math.max(fg.L, bg.L) + 0.05) / (Math.min(fg.L, bg.L) + 0.05);
    const size = parseFloat(cs.fontSize), bold = +cs.fontWeight >= 700;
    const need = size >= 24 || (bold && size >= 18.66) ? 3 : 4.5;
    if (ratio < need && !el.disabled && !el.closest("[disabled],[aria-disabled=true]")) out.lowContrast.push(`${label(el)} ${ratio.toFixed(2)}:1 (${cs.color} ${size}px)`);
  }
  for (const k of ["cutOff", "clipped", "overlaps", "small", "smallPrimary", "lowContrast"]) out[k] = [...new Set(out[k])];
  return out;
};

// ------------------------------------------------------------------ helpers
const results = [];
const failures = [];
const log = (...a) => console.log(...a);
const fail = (where, what) => {
  failures.push(`${where}: ${what}`);
  log(`  FAIL ${where}: ${what}`);
};

/** Real click on a selector; on failure, say what was on top of it. */
async function realClick(page, sel) {
  const el = page.locator(sel).first();
  if (!(await el.isVisible().catch(() => false))) return "not visible";
  try {
    await el.scrollIntoViewIfNeeded({ timeout: 1500 }).catch(() => {});
    await el.click({ timeout: 2500 });
    return "ok";
  } catch {
    return "blocked: " + (await page.evaluate((s) => {
      const r = document.querySelector(s).getBoundingClientRect();
      const h = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      return h ? `${h.tagName.toLowerCase()}#${h.id}.${String(h.className).split(" ")[0]}` : "none";
    }, sel));
  }
}

async function tab(page, where, id) {
  const r = await realClick(page, id);
  if (r !== "ok") {
    fail(where, `tab ${id} ${r}`);
    await page.evaluate((s) => document.querySelector(s)?.click(), id);
  }
  return r;
}

async function setTheme(page, theme) {
  for (let i = 0; i < 2; i++) {
    // "light dark" (no saved choice) follows the system setting, which the browser context sets.
    const dark = await page.evaluate(() => {
      const c = document.querySelector('meta[name="color-scheme"]')?.content;
      return c === "dark" || (c !== "light" && matchMedia("(prefers-color-scheme: dark)").matches);
    });
    if ((theme === "dark") === dark) return true;
    await page.evaluate(() => document.getElementById("theme-toggle")?.click());
    await page.waitForTimeout(500);
  }
  return false;
}

async function shot(page, vp, theme, view, extra = {}) {
  const name = `${vp[0]}x${vp[1]}-${theme}-${view}.png`;
  const where = name.replace(/\.png$/, "");
  await page.mouse.move(1, 1);
  await page.waitForTimeout(400);
  await page.screenshot({ path: path.join(OUT, name) });
  const scan = await page.evaluate(SCAN, { phone: vp[0] < 500, primarySel: PRIMARY });
  results.push({ shot: name, vp: vp.join("x"), theme, view, ...extra, ...scan });
  log(name, `overflowX=${scan.docOverflowX} cut=${scan.cutOff.length} clip=${scan.clipped.length} ovl=${scan.overlaps.length} small=${scan.small.length} smallPrimary=${scan.smallPrimary.length} lowC=${scan.lowContrast.length}`, JSON.stringify(extra));
  if (vp[0] < 1000) {
    if (scan.docOverflowX) fail(where, `page scrolls sideways (${scan.docOverflowX}px wide)`);
    if (scan.cutOff.length) fail(where, `controls cut off by the window: ${scan.cutOff.slice(0, 4).join("; ")}`);
    if (scan.overlaps.length) fail(where, `overlapping controls: ${scan.overlaps.slice(0, 4).join("; ")}`);
    if (scan.smallPrimary.length) fail(where, `${scan.smallPrimary.length} primary controls under 44 px: ${scan.smallPrimary.slice(0, 6).join("; ")}`);
  }
  return scan;
}

/** Sidebar reachable at drawer widths: open it with the menu button, choose a table. */
async function checkDrawer(page, where) {
  const toggle = await page.locator("#nav-toggle").isVisible().catch(() => false);
  if (!toggle) {
    // At drawer widths (<= 960 px, nav-drawer.js DRAWER_MAX) the menu button must be there.
    const narrow = await page.evaluate(() => innerWidth <= 960);
    if (narrow) fail(where, "no menu button at a drawer width");
    return narrow ? "missing" : "no drawer (sidebar is a column)";
  }
  const open = async () => {
    const r = await realClick(page, "#nav-toggle");
    await page.waitForTimeout(350);
    return r;
  };
  const isOpen = () => page.evaluate(() => document.body.classList.contains("nav-open"));
  const focusIn = () => page.evaluate(() => !!document.activeElement?.closest?.("#sidebar"));
  let r = await open();
  if (r !== "ok") return fail(where, `menu button ${r}`), r;
  const inView = await page.evaluate(() => {
    const s = document.getElementById("sidebar").getBoundingClientRect();
    return s.left >= -1 && s.right <= innerWidth + 1 && s.width > 200;
  });
  if (!inView) return fail(where, "drawer did not open into the window"), "not in view";
  await page.screenshot({ path: path.join(OUT, `${where}-00-drawer.png`) });
  // Modal while open: focus starts on the current table, the page behind is inert, Tab and
  // Shift+Tab stay inside, Escape closes and focus returns to the menu button.
  const modal = await page.evaluate(() => ({
    onActive: !!document.activeElement?.matches?.("#table-list .nav-item.active"),
    inert: document.querySelector(".main-area")?.hasAttribute("inert"),
    dialog: document.getElementById("sidebar").getAttribute("aria-modal") === "true",
  }));
  if (!modal.onActive) fail(where, "drawer did not focus the current table");
  if (!modal.inert || !modal.dialog) fail(where, `drawer not modal: ${JSON.stringify(modal)}`);
  const tabs = await page.evaluate(() => document.querySelectorAll("#sidebar button, #sidebar [tabindex='0']").length);
  for (let i = 0; i < tabs + 3; i++) await page.keyboard.press("Tab");
  if (!(await focusIn())) fail(where, "Tab left the open drawer");
  for (let i = 0; i < tabs + 3; i++) await page.keyboard.press("Shift+Tab");
  if (!(await focusIn())) fail(where, "Shift+Tab left the open drawer");
  await page.keyboard.press("Escape");
  await page.waitForTimeout(300);
  const esc = await page.evaluate(() => ({
    closed: !document.body.classList.contains("nav-open"),
    onToggle: document.activeElement?.id === "nav-toggle",
    inert: document.querySelector(".main-area")?.hasAttribute("inert"),
  }));
  if (!esc.closed || !esc.onToggle || esc.inert) fail(where, `Escape: ${JSON.stringify(esc)}`);
  // The drawer's own Close button.
  await open();
  r = await realClick(page, "#nav-close");
  await page.waitForTimeout(300);
  if (r !== "ok" || (await isOpen())) fail(where, `Close button ${r}`);
  // Choosing a table closes the drawer and focus lands in the page, not on <body>.
  await open();
  r = await realClick(page, '#table-list .nav-item[data-name="Sales"], #table-list .nav-item');
  if (r !== "ok") return fail(where, `table in drawer ${r}`), r;
  await page.waitForTimeout(350);
  const after = await page.evaluate(() => ({
    closed: !document.body.classList.contains("nav-open"),
    landed: document.activeElement !== document.body && !document.activeElement?.closest?.("#sidebar"),
  }));
  if (!after.closed) fail(where, "drawer stayed open after choosing a table");
  if (!after.landed) fail(where, "focus was lost after choosing a table");
  return after.closed && after.landed ? "ok: modal (focus, inert, Tab cycle, Escape, Close), table chosen, closed" : "failed";
}

// ------------------------------------------------------------------ run
const projDir = makeProject();
let srv;
let browser;
try {
  browser = await chromium.launch({
    headless: true,
    ...(process.env.CHROMIUM ? { executablePath: process.env.CHROMIUM } : {}),
    args: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"],
  });
  srv = await startServer(projDir);
  log("server", redact(srv.url));
  const call = api(srv);
  const seed = (save, title, x, y) => call("/api/chart", { table: "Sales", save, spec: { mark: "bar", title, encodings: { x: { field: x }, y: { field: y, aggregate: "sum" } } } });
  log("seed charts", await seed("rev_by_region", "Revenue by Region", "Region", "Amount"), await seed("units_by_region", "Units by Region", "Region", "Units"), await seed("amount_by_product", "Amount by Product", "Product", "Amount"));
  const tiles = [
    { id: "chart1", kind: "chart", chart: "rev_by_region", x: 0, y: 0, w: 6, h: 4 },
    { id: "chart2", kind: "chart", chart: "units_by_region", x: 6, y: 0, w: 6, h: 4 },
    { id: "chart3", kind: "chart", chart: "amount_by_product", x: 0, y: 4, w: 4, h: 3 },
    { id: "kpi1", kind: "kpi", title: "Total amount", sql: "SELECT sum(Amount) AS v FROM Sales", x: 4, y: 4, w: 4, h: 3 },
    { id: "table1", kind: "table", title: "Rows by region", sql: "SELECT Region, Product, Amount FROM Sales ORDER BY 1, 2", x: 8, y: 4, w: 4, h: 3 },
  ];
  log("seed dashboard", await call("/api/dashboards/rel-board", { dashboard: { name: "rel-board", title: "Release check board", version: 2, filters: [], cross_filter: true, pages: [{ id: "page1", title: "Overview", columns: 12, tiles }] } }, "PUT"));
  log("seed relationship", await call("/api/model/relationships", { from: { table: "Sales", column: "Product" }, to: { table: "Products", column: "Product" }, cardinality: "many_to_one", cross_filter: "single", active: true }));

  for (const vp of SIZES) for (const theme of THEMES) {
    const where = `${vp[0]}x${vp[1]}-${theme}`;
    const ctx = await browser.newContext({ viewport: { width: vp[0], height: vp[1] }, colorScheme: theme, hasTouch: vp[0] < 1000, isMobile: vp[0] < 500, deviceScaleFactor: 1 });
    const page = await ctx.newPage();
    const errs = [];
    page.on("pageerror", (e) => errs.push(e.message));
    await page.goto(srv.url, { waitUntil: "networkidle" });
    const themeOk = await setTheme(page, theme);
    const drawer = vp[0] < 1000 ? await checkDrawer(page, where) : "n/a";

    let reach = await tab(page, where, "#tab-table");
    await page.waitForTimeout(600);
    await shot(page, vp, theme, "01-table", { themeOk, drawer, tabReachable: reach });

    reach = await tab(page, where, "#tab-notebook");
    await page.waitForTimeout(400);
    if ((await page.locator(".nb-cell").count()) < 1) {
      await page.evaluate(() => document.getElementById("nb-add-sql")?.click());
      const cell = page.locator(".nb-cell").last();
      await cell.locator("textarea.nb-editor").fill("SELECT Region, Product, sum(Amount) AS amount FROM Sales GROUP BY ALL ORDER BY 1, 2");
      await cell.getByRole("button", { name: "Run" }).click().catch(() => {});
      await page.waitForTimeout(1200);
    }
    await page.evaluate(() => document.querySelector("#notebook-cells")?.scrollTo(0, 0));
    await shot(page, vp, theme, "02-notebook", { tabReachable: reach });

    reach = await tab(page, where, "#tab-charts");
    await page.evaluate(() => [...document.querySelectorAll("#chart-list .nav-item")].find((e) => /rev_by_region/.test(e.textContent))?.click());
    await page.waitForSelector("#cb-chart-canvas canvas", { timeout: 10000 }).catch(() => {});
    await page.waitForTimeout(700);
    const canvasW = await page.evaluate(() => Math.round(document.getElementById("cb-chart-canvas")?.getBoundingClientRect().width || 0));
    if (vp[0] >= 500 && vp[0] < 1000 && canvasW < 320) fail(`${where}-03-chart-builder`, `chart preview only ${canvasW}px wide`);
    await shot(page, vp, theme, "03-chart-builder", { tabReachable: reach, canvasW });

    await page.evaluate(() => document.getElementById("cb-gallery")?.scrollIntoView({ block: "center" }));
    await page.waitForTimeout(300);
    await shot(page, vp, theme, "04-visual-gallery");

    const veBtn = await page.locator("#cb-new-visual").isVisible().catch(() => false);
    await page.evaluate(() => document.getElementById("cb-new-visual")?.click());
    const veOpen = await page.waitForSelector("#cbx-ve[open]", { timeout: 5000 }).then(() => true).catch(() => false);
    await page.waitForSelector("#ve-preview canvas", { timeout: 6000 }).catch(() => {});
    const veErrorShown = await page.evaluate(() => { const e = document.getElementById("ve-error"); return !!e && !e.hidden && !!e.textContent.trim(); });
    if (veErrorShown) fail(`${where}-05-visual-editor`, "validation error shown before any edit");
    await shot(page, vp, theme, "05-visual-editor", { veButtonVisible: veBtn, veOpen, veErrorShown });
    await page.keyboard.press("Escape").catch(() => {});
    await page.waitForTimeout(200);

    await page.evaluate(() => { location.hash = "dash=rel-board"; });
    reach = await tab(page, where, "#tab-dashboard");
    await page.evaluate(() => [...document.querySelectorAll("#dash-list .nav-item, #dash-list .nav-name")].find((e) => /Release check board|rel-board/.test(e.textContent))?.click());
    await page.waitForSelector('.dtile[data-id="chart1"] .dtile-chart canvas', { timeout: 10000 }).catch(() => {});
    await page.waitForTimeout(1000);
    await shot(page, vp, theme, "06-dashboard", { tabReachable: reach });
    let cross = "not attempted";
    try {
      await page.evaluate(() => document.querySelector('.dtile[data-id="chart1"]')?.scrollIntoView({ block: "center" }));
      await page.waitForTimeout(400);
      const pt = await page.evaluate(() => {
        const el = document.querySelector('.dtile[data-id="chart1"] .dtile-chart');
        const inst = window.echarts.getInstanceByDom(el);
        const r = el.getBoundingClientRect();
        const [px, py] = inst.convertToPixel({ xAxisIndex: 0, yAxisIndex: 0 }, ["East", 20]);
        return { x: r.left + px, y: r.top + py };
      });
      await page.mouse.click(pt.x, pt.y);
      await page.waitForSelector(".dchip.cross", { timeout: 5000 });
      await page.waitForTimeout(600);
      cross = `ok: chip shown, table1 rows=${await page.locator('.dtile[data-id="table1"] tbody tr').count()}`;
    } catch (e) {
      cross = "failed: " + e.message.split("\n")[0];
      fail(`${where}-07`, `cross-filter click ${cross}`);
    }
    await page.evaluate(() => { scrollTo(0, 0); document.querySelector(".dash2-scroll")?.scrollTo(0, 0); });
    await shot(page, vp, theme, "07-dashboard-crossfiltered", { cross });

    reach = await tab(page, where, "#tab-table");
    await page.evaluate(() => [...document.querySelectorAll("#table-list .nav-item")].find((e) => /Sales/.test(e.textContent))?.click());
    await page.waitForTimeout(400);
    const cleanBtn = await realClick(page, "#clean-open-btn");
    if (cleanBtn !== "ok") {
      fail(`${where}-08-clean`, `Clean data button ${cleanBtn}`);
      await page.evaluate(() => document.getElementById("clean-open-btn")?.click());
    }
    await page.waitForSelector("#panel-clean .cl-grid tbody tr", { timeout: 15000 }).catch(() => {});
    await page.waitForTimeout(700);
    const cleanOverlap = await page.evaluate(() => {
      const g = document.querySelector("#panel-clean .cl-grid-wrap")?.getBoundingClientRect();
      const s = document.querySelector("#panel-clean .cl-side")?.getBoundingClientRect();
      if (!g || !s || !s.width) return 0;
      return Math.max(0, Math.min(g.right, s.right) - Math.max(g.left, s.left)) * Math.max(0, Math.min(g.bottom, s.bottom) - Math.max(g.top, s.top));
    });
    if (vp[0] < 1000 && cleanOverlap > 0) fail(`${where}-08-clean`, `grid sits under the Applied-steps pane (${cleanOverlap} px²)`);
    await shot(page, vp, theme, "08-clean", { cleanButton: cleanBtn, cleanOverlap });

    reach = await tab(page, where, "#tab-model");
    await page.waitForTimeout(1600);
    const modelTab = await page.evaluate(() => {
      const t = document.getElementById("tab-model").getBoundingClientRect();
      const bar = document.querySelector(".tab-bar").getBoundingClientRect();
      const hit = document.elementFromPoint(t.left + t.width / 2, t.top + t.height / 2);
      return { fully: t.left >= bar.left - 1 && t.right <= bar.right + 1, onTop: !!hit && document.getElementById("tab-model").contains(hit) };
    });
    if (vp[0] >= 500 && vp[0] < 1000 && !(modelTab.fully && modelTab.onTop)) fail(`${where}-09-model`, `Model tab clipped or covered ${JSON.stringify(modelTab)}`);
    await shot(page, vp, theme, "09-model", { tabReachable: reach, modelTab });
    if (errs.length) fail(where, `page errors: ${errs.join(" | ")}`);
    results.push({ shot: `${where} page errors`, errs });
    await ctx.close();
  }
} catch (e) {
  log("FATAL", e.stack);
  failures.push("fatal: " + e.message);
} finally {
  await stopServer(srv);
  await browser?.close();
  fs.rmSync(projDir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  fs.writeFileSync(path.join(OUT, "layout-metrics.json"), JSON.stringify({ failures, results }, null, 2));
}
log(failures.length ? `\nLAYOUT CHECK FAILED (${failures.length})` : "\nLAYOUT CHECK PASSED");
process.exit(failures.length ? 1 : 0);
