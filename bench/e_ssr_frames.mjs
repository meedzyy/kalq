// Track E: headless (no browser, no DOM) ECharts SSR -> SVG -> PNG frame throughput.
// Feasibility check for PNG/SVG/PDF export and MP4/GIF frame export from the CLI.
// Setup (outside repo):  npm i echarts@6.1.0 @resvg/resvg-js
// Run:  node bench/e_ssr_frames.mjs   (with NODE_PATH pointing at that node_modules)
// In the product the same JS would run in an embedded runtime (deno_core / rquickjs,
// as the `charming` crate does) and rasterise with the `resvg` crate directly.
import { createRequire } from "module";
const require = createRequire(process.env.NODE_PATH ? process.env.NODE_PATH + "/" : import.meta.url);
const echarts = require("echarts");
const { Resvg } = require("@resvg/resvg-js");

// Load ONE font file instead of scanning system fonts per frame (resvg-js rescans per
// instance; the Rust `resvg` crate would build its fontdb once per process).
const FONT = { loadSystemFonts: false, fontFiles: ["/System/Library/Fonts/Supplemental/Arial.ttf"], defaultFontFamily: "Arial" };

function bench(label, makeOption, frames, w = 1280, h = 720) {
  // warm-up (JIT)
  for (let f = 0; f < 3; f++) {
    const ch = echarts.init(null, null, { renderer: "svg", ssr: true, width: w, height: h });
    ch.setOption({ animation: false, ...makeOption(f) }); ch.renderToSVGString(); ch.dispose();
  }
  let svgBytes = 0, pngBytes = 0;
  const t0 = performance.now(); const c0 = process.cpuUsage();
  let tSvg = 0, tPng = 0;
  for (let f = 0; f < frames; f++) {
    const a = performance.now();
    const chart = echarts.init(null, null, { renderer: "svg", ssr: true, width: w, height: h });
    chart.setOption({ animation: false, ...makeOption(f) });
    const svg = chart.renderToSVGString();
    chart.dispose();
    const b = performance.now();
    const png = new Resvg(svg, { fitTo: { mode: "width", value: w }, font: FONT }).render().asPng();
    const c = performance.now();
    tSvg += b - a; tPng += c - b; svgBytes += svg.length; pngBytes += png.length;
  }
  const total = performance.now() - t0;
  const cu = process.cpuUsage(c0); const cpuMs = (cu.user + cu.system) / 1000;
  console.log(`${label.padEnd(44)} frames=${frames} svg=${(tSvg / frames).toFixed(1)}ms png=${(tPng / frames).toFixed(1)}ms ` +
    `-> ${(1000 * frames / total).toFixed(1)} fps wall, cpu=${(cpuMs / frames).toFixed(1)}ms/frame (${(1000 * frames / cpuMs).toFixed(1)} fps/core)  svg≈${(svgBytes / frames / 1024).toFixed(0)}KB png≈${(pngBytes / frames / 1024).toFixed(0)}KB`);
}

const cats = Array.from({ length: 20 }, (_, i) => "Item " + i);
bench("bar-chart race frame (20 bars, labels)", f => ({
  xAxis: { type: "value" }, yAxis: { type: "category", data: cats },
  series: [{ type: "bar", data: cats.map((_, i) => Math.round(1000 * Math.abs(Math.sin(i + f / 10)))), label: { show: true, position: "right" } }],
  title: { text: "Year " + (1950 + f) },
}), 30);

function scatter(n) {
  const d = new Array(n);
  for (let i = 0; i < n; i++) d[i] = [Math.random(), Math.random(), Math.random() * 10];
  return d;
}
for (const n of [1000, 10000, 100000]) {
  const data = scatter(n);
  bench(`scatter ${n} pts (colour+size via visualMap)`, () => ({
    xAxis: {}, yAxis: {},
    visualMap: { dimension: 2, min: 0, max: 10, inRange: { color: ["#313695", "#fee090", "#a50026"] }, show: false },
    series: [{ type: "scatter", symbolSize: 3, data }],
  }), n >= 100000 ? 1 : 5);
}
