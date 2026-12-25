// Per-chart export: standalone HTML (server, via kalq_viz::render_html), PNG and SVG (client ECharts).

import { apiDownload, isDarkTheme, toast } from "./api.js";
import { openPopover } from "./popover.js";
import { polishOption } from "./chart-fix.js";
import { MARKS_3D } from "./chart-marks.js";

function saveUrl(url, filename) {
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  a.remove();
}

export function safeName(name) {
  return String(name || "chart").replace(/[^\p{L}\p{N}_-]+/gu, "_") || "chart";
}

const SVG_3D_NOTE = "SVG is not available for 3D charts: they are drawn with WebGL (pixels, not vectors). Use the high-resolution PNG instead.";
export { SVG_3D_NOTE };

/** Render `option` into an off-screen ECharts instance, hand it to `fn`, and always clean up. */
function withOffscreen(option, w, h, renderer, fn) {
  const host = document.createElement("div");
  host.style.cssText = `position:fixed;left:-10000px;top:0;width:${w}px;height:${h}px`;
  document.body.appendChild(host);
  let inst = null;
  try {
    inst = window.echarts.init(host, isDarkTheme() ? "dark" : null, { renderer, width: w, height: h });
    const bg = isDarkTheme() ? "#131820" : "#ffffff";
    const opt = polishOption(option);
    opt.backgroundColor = bg;
    if (opt.baseOption) opt.baseOption.backgroundColor = bg;
    const anim = { animation: false, animationDuration: 0 };
    Object.assign(opt, anim);
    if (opt.baseOption) {
      Object.assign(opt.baseOption, anim);
      if (opt.baseOption.timeline) opt.baseOption.timeline = Object.assign({}, opt.baseOption.timeline, { autoPlay: false });
    }
    inst.setOption(opt, true);
    return fn(inst);
  } finally {
    if (inst) inst.dispose();
    host.remove();
  }
}

/**
 * PNG download. With `option` the chart is re-rendered off-screen with full layout polish (and its title,
 * which dashboard cards hide); otherwise the live instance is used. 3D charts always use the live canvas.
 */
export function exportPng(inst, name, { option = null, pixelRatio = 2 } = {}) {
  if (!inst) return toast("Nothing to export yet", "error");
  try {
    const bg = isDarkTheme() ? "#131820" : "#ffffff";
    let url;
    if (option && window.echarts) {
      const w = Math.max(320, inst.getWidth());
      const h = Math.max(240, inst.getHeight());
      url = withOffscreen(option, w, h, "canvas", (o) => o.getDataURL({ type: "png", pixelRatio, backgroundColor: bg }));
    } else {
      url = inst.getDataURL({ type: "png", pixelRatio, backgroundColor: bg });
    }
    saveUrl(url, `${safeName(name)}${pixelRatio >= 3 ? "-3x" : ""}.png`);
    toast(pixelRatio >= 3 ? "Downloaded high-resolution PNG" : "Downloaded PNG", "success");
  } catch (err) {
    toast(err.message, "error");
  }
}

/** Re-render the (raw) option with the SVG renderer off-screen and download the vector markup. */
export function exportSvg(inst, option, name) {
  if (!inst || !window.echarts) return toast("Nothing to export yet", "error");
  const w = Math.max(320, inst.getWidth());
  const h = Math.max(240, inst.getHeight());
  try {
    const url = withOffscreen(JSON.parse(JSON.stringify(option)), w, h, "svg", (o) => o.getDataURL({ type: "svg" }));
    if (!url) throw new Error("This chart type cannot be exported as SVG (try PNG)");
    saveUrl(url, `${safeName(name)}.svg`);
    toast("Downloaded SVG", "success");
  } catch (err) {
    toast(err.message, "error");
  }
}

/** Standalone interactive HTML for a not-yet-saved spec. */
export async function exportHtmlSpec(body, name) {
  try {
    await apiDownload("/api/chart/html", { method: "POST", body: JSON.stringify(body) }, `${safeName(name)}.html`);
    toast("Downloaded standalone HTML", "success");
  } catch (err) {
    toast(err.message, "error");
  }
}

/** Standalone interactive HTML for a saved chart. */
export async function exportHtmlSaved(name) {
  try {
    await apiDownload(`/api/charts/${encodeURIComponent(name)}/html`, { method: "GET" }, `${safeName(name)}.html`);
    toast("Downloaded standalone HTML", "success");
  } catch (err) {
    toast(err.message, "error");
  }
}

// ---------------------------------------------------------------- dashboard cards
// Cards are built by dashboard.js; an observer adds an Export menu to each so no per-chart code
// has to live there. The card's title is the saved chart name; the live ECharts instance gives PNG/SVG.

function addCardExport(card) {
  if (card.dataset.exportReady) return;
  const head = card.querySelector(".dash-card-header");
  const title = card.querySelector(".dash-card-title");
  if (!head || !title) return;
  card.dataset.exportReady = "1";
  const btn = document.createElement("button");
  btn.type = "button";
  btn.className = "btn btn-ghost btn-sm card-export-btn";
  btn.textContent = "Export";
  btn.setAttribute("aria-haspopup", "dialog");
  btn.setAttribute("aria-expanded", "false");
  btn.setAttribute("aria-label", `Export chart ${title.textContent}`);
  btn.addEventListener("click", () =>
    openPopover(
      btn,
      (box, close) => {
        const name = card.dataset.chart || title.textContent.trim();
        const canvas = card.querySelector(".dash-chart");
        const inst = () => window.echarts?.getInstanceByDom(canvas);
        const raw = () => canvas._kalqOption || inst()?.getOption();
        const is3d = MARKS_3D.has(card.dataset.mark);
        // 3D renders through WebGL: keep the live canvas; 2D re-renders with its title and layout polish
        const png = (pixelRatio) => exportPng(inst(), name, { option: is3d ? null : raw(), pixelRatio });
        const items = [
          ["html", "Interactive HTML", "", () => exportHtmlSaved(name)],
          ["png", "PNG image", "", () => png(2)],
          ["png3x", "PNG, high resolution (3x)", "", () => png(3)],
          ["svg", "SVG vector", is3d ? SVG_3D_NOTE : "", () => exportSvg(inst(), raw(), name)],
        ];
        for (const [kind, label, blocked, run] of items) {
          const b = document.createElement("button");
          b.type = "button";
          b.className = "kpop-item";
          b.dataset.export = kind;
          b.innerHTML = "<b></b>";
          b.firstChild.textContent = label;
          if (blocked) {
            b.setAttribute("aria-disabled", "true");
            b.title = blocked;
            b.classList.add("is-disabled");
          }
          b.addEventListener("click", () => {
            if (blocked) return toast(blocked, "error");
            close();
            run();
          });
          box.appendChild(b);
        }
      },
      { label: "Export chart", align: "right" }
    )
  );
  const edit = head.querySelector("button");
  head.insertBefore(btn, edit ? edit.nextSibling : null);
}

let observing = false;
export function enhanceDashboardCards() {
  if (observing) return;
  observing = true;
  const scan = () => document.querySelectorAll(".dash-card").forEach(addCardExport);
  new MutationObserver(scan).observe(document.body, { childList: true, subtree: true });
  scan();
}
