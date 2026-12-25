// Client-side layout post-processing for ECharts options produced by kalq-viz.
//
// The engine emits compact defaults; the places that show a chart (builder, dashboard cards, PNG/SVG
// export, and the standalone HTML export via a server-injected copy of this file) run the option
// through `polishOption` so titles, legends, axis names and the plot area never collide or clip.
// Keep this file dependency-free and free of `export` anywhere but at the start of a line: the server
// embeds it verbatim (minus `export `) into exported HTML.

const PAD = 8; // top padding above the first row
const TITLE_ROW = 28;
const SUBTITLE_ROW = 20;
const LEGEND_ROW = 28;
const NAME_ROW = 26; // the value-axis title sits in a row above the plot
const ROW_GAP = 8; // vertical separation between rows

function asArray(v) {
  return Array.isArray(v) ? v : v ? [v] : [];
}

function px(v) {
  return typeof v === "number" && isFinite(v) ? v : 0;
}

function copyEach(v) {
  if (Array.isArray(v)) return v.map((x) => (x && typeof x === "object" ? Object.assign({}, x) : x));
  return v && typeof v === "object" ? Object.assign({}, v) : v;
}

function is3d(o) {
  return !!(o.grid3D || o.xAxis3D || o.yAxis3D || o.zAxis3D || o.globe || o.geo);
}

/** Readable colour/size legend labels: "37.9k", "1.2M", "0.35" instead of "37940.00". */
function legendNum(v) {
  if (typeof v !== "number" || !Number.isFinite(v)) return String(v);
  const a = Math.abs(v);
  const u = a >= 1e12 ? [1e12, "T"] : a >= 1e9 ? [1e9, "B"] : a >= 1e6 ? [1e6, "M"] : a >= 1e4 ? [1e3, "k"] : null;
  if (u) {
    const n = v / u[0];
    return n.toLocaleString("en", { maximumFractionDigits: Math.abs(n) >= 100 ? 0 : 1 }) + u[1];
  }
  return v.toLocaleString("en", { maximumFractionDigits: a >= 100 ? 0 : a >= 1 ? 2 : 4 });
}

function polishOne(o, ctx) {
  // ---- continuous visual maps (colour/size legends): format their end labels
  if (o.visualMap) {
    const fixVm = (vm) =>
      vm && typeof vm === "object" && vm.type !== "piecewise" && !vm.pieces && !vm.categories && vm.formatter === undefined
        ? Object.assign({}, vm, { formatter: legendNum })
        : vm;
    o.visualMap = Array.isArray(o.visualMap) ? o.visualMap.map(fixVm) : fixVm(o.visualMap);
  }

  // ---- title row (a card already shows the title as its header, so only the subtitle may remain,
  // as a single small line)
  let titles = asArray(copyEach(o.title)).filter(Boolean);
  if (ctx.card) {
    titles.forEach((t) => {
      t.text = t.subtext || "";
      t.subtext = "";
      t.textStyle = Object.assign({}, t.textStyle, { fontSize: 12, fontWeight: "normal" });
    });
  }
  titles = titles.filter((t) => t.text || t.subtext);
  let titleH = 0;
  titles.forEach((t) => {
    if (t.top === undefined) t.top = PAD - 2;
    if (t.text) titleH += t.textStyle && t.textStyle.fontSize ? t.textStyle.fontSize + 10 : TITLE_ROW;
    if (t.subtext) titleH += SUBTITLE_ROW;
  });
  if (titles.length) o.title = Array.isArray(o.title) ? titles : titles[0];
  else delete o.title;

  // ---- legend row directly under the title (never on top of the axis titles)
  let legendH = 0;
  if (o.legend && !Array.isArray(o.legend)) {
    const lg = Object.assign({}, o.legend);
    const side = lg.orient === "vertical" || lg.left === "right" || lg.right !== undefined;
    const bottom = lg.bottom !== undefined || lg.top === "bottom";
    if (!side && !bottom) {
      lg.top = (titleH ? PAD + titleH : PAD) + 2;
      lg.pageIconSize = lg.pageIconSize || 11;
      legendH = LEGEND_ROW;
      if (o.toolbox) {
        // keep the legend clear of the toolbox icons at the top right
        const n = Object.keys((o.toolbox && o.toolbox.feature) || {}).length || 4;
        lg.left = 0;
        lg.right = Math.max(px(lg.right), n * 28 + 24);
      }
    } else if (bottom) {
      lg.bottom = Math.max(px(lg.bottom), 4);
    }
    o.legend = lg;
  }

  if (is3d(o) || !o.grid) return;

  const multi = Array.isArray(o.grid);
  const grids = asArray(copyEach(o.grid));
  const xs = asArray(copyEach(o.xAxis));
  const ys = asArray(copyEach(o.yAxis));
  const xName = xs.some((a) => a && a.name);
  const yName = ys.some((a) => a && a.name);

  // ---- axis titles: x centred under the axis (no right-edge clipping), y left-aligned above it
  let manyCats = false;
  xs.forEach((a) => {
    if (!a || !a.name) return;
    if (Array.isArray(a.data) && a.data.length > 10) manyCats = true;
    if (!a.nameLocation) a.nameLocation = "middle";
    if (a.nameLocation === "middle" && a.nameGap === undefined) a.nameGap = 34;
  });
  if (manyCats) xs.forEach((a) => a && a.name && a.nameLocation === "middle" && (a.nameGap = 52));
  ys.forEach((a) => {
    if (!a || !a.name) return;
    if (!a.nameLocation || a.nameLocation === "end") {
      a.nameTextStyle = Object.assign({}, a.nameTextStyle, { align: "left" });
      a.nameGap = Math.max(a.nameGap || 0, 14);
    }
  });

  grids.forEach((g) => {
    g.containLabel = true;
    if (multi) return; // facets position each grid explicitly
    const rows = (titleH ? PAD + titleH + ROW_GAP : PAD) + (legendH ? legendH + ROW_GAP : 0);
    const needTop = rows + (yName ? NAME_ROW : 10);
    g.top = Math.max(px(g.top), needTop);
    g.right = Math.max(px(g.right), 32);
    const lgBottom = o.legend && !Array.isArray(o.legend) && (o.legend.bottom !== undefined || o.legend.top === "bottom");
    const needBottom = (xName ? (manyCats ? 88 : 66) : 36) + (lgBottom ? LEGEND_ROW : 0);
    g.bottom = Math.max(px(g.bottom), needBottom);
  });

  o.grid = multi ? grids : grids[0];
  if (o.xAxis) o.xAxis = Array.isArray(o.xAxis) ? xs : xs[0];
  if (o.yAxis) o.yAxis = Array.isArray(o.yAxis) ? ys : ys[0];
}

/**
 * Returns a layout-corrected copy of an ECharts option (original untouched).
 * ctx.card: the chart sits under a card header that already shows its title.
 */
export function polishOption(opt, ctx) {
  if (!opt || typeof opt !== "object") return opt;
  const c = ctx || {};
  const out = Object.assign({}, opt);
  if (out.baseOption) {
    out.baseOption = Object.assign({}, out.baseOption);
    polishOne(out.baseOption, c);
    if (c.card && Array.isArray(out.options)) {
      out.options = out.options.map((frame) => {
        if (!frame || typeof frame !== "object") return frame;
        const copy = Object.assign({}, frame);
        delete copy.title;
        return copy;
      });
    }
  } else {
    polishOne(out, c);
  }
  return out;
}

/** Hide ECharts' own timeline bar (the builder & dashboard cards show accessible playback controls). */
export function hideTimeline(opt) {
  if (!opt || !opt.baseOption || !opt.baseOption.timeline) return opt;
  const base = Object.assign({}, opt.baseOption);
  base.timeline = Object.assign({}, base.timeline, { show: false, autoPlay: false });
  const hasNote = Array.isArray(base.graphic) && base.graphic.some((g) => g && g.type === "text" && g.bottom !== undefined);
  let hasSizeVm = false;
  if (base.visualMap) {
    const adjustVm = (vm) => {
      if (vm && vm.inRange && Array.isArray(vm.inRange.symbolSize)) {
        hasSizeVm = true;
        return Object.assign({}, vm, { bottom: hasNote ? 28 : 8 });
      }
      return vm;
    };
    base.visualMap = Array.isArray(base.visualMap) ? base.visualMap.map(adjustVm) : adjustVm(base.visualMap);
  }
  if (base.grid && !Array.isArray(base.grid)) {
    const g = Object.assign({}, base.grid);
    g.bottom = hasSizeVm ? (hasNote ? 96 : 78) : hasNote ? 60 : 44;
    base.grid = g;
  }
  return Object.assign({}, opt, { baseOption: base });
}
