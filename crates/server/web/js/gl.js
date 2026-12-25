// Lazy loader for echarts-gl (WebGL 3D + globe). The core ECharts bundle is always loaded; the GL
// extension (~700 KB) is only fetched the first time an option actually needs it.
//
// echarts-gl compiles a handful of post-effect size expressions ("expr(width * 1.0 / 2)") with
// `new Function`, which the Studio CSP (no 'unsafe-eval') forbids. Instead of loosening the CSP the
// loader routes that single call to `compileSizeExpr`, a tiny arithmetic evaluator that only knows
// numbers, width/height/dpr, + - * / and parentheses/arrays.

let pending = null;

const GL_SERIES = /(3D|GL)$/;
const EXPR_CALL = 'new Function("width","height","dpr","return "+t[1])';

/** True when an ECharts option (or a baseOption/options timeline wrapper) uses echarts-gl components. */
export function needsGl(option) {
  if (!option || typeof option !== "object") return false;
  const one = (o) => {
    if (!o || typeof o !== "object") return false;
    if (o.grid3D || o.xAxis3D || o.yAxis3D || o.zAxis3D || o.globe || o.geo3D || o.mapbox3D) return true;
    const series = Array.isArray(o.series) ? o.series : o.series ? [o.series] : [];
    return series.some((s) => s && typeof s.type === "string" && GL_SERIES.test(s.type));
  };
  if (one(option) || one(option.baseOption)) return true;
  return Array.isArray(option.options) && option.options.some(one);
}

/**
 * Compile "width * 1.0 / 2" or "[width / 4, height / 4]" into (width, height, dpr) => value.
 * Throws on anything that is not plain arithmetic over those three names.
 */
export function compileSizeExpr(src) {
  const toks = String(src).match(/\d+(?:\.\d+)?|[A-Za-z_]+|[-+*/()[\],]|\S/g) || [];
  let i = 0;
  const peek = () => toks[i];
  const take = (t) => {
    if (t !== undefined && toks[i] !== t) throw new Error("Invalid expression.");
    return toks[i++];
  };
  const VARS = { width: 0, height: 1, dpr: 2 };
  function factor() {
    const t = take();
    if (t === undefined) throw new Error("Invalid expression.");
    if (t === "-") {
      const f = factor();
      return (v) => -f(v);
    }
    if (t === "(") {
      const e = expr();
      take(")");
      return e;
    }
    if (/^\d/.test(t)) {
      const n = Number(t);
      return () => n;
    }
    if (t in VARS) {
      const k = VARS[t];
      return (v) => v[k];
    }
    throw new Error("Invalid expression.");
  }
  function term() {
    let a = factor();
    while (peek() === "*" || peek() === "/") {
      const op = take();
      const l = a;
      const r = factor();
      a = op === "*" ? (v) => l(v) * r(v) : (v) => l(v) / r(v);
    }
    return a;
  }
  function expr() {
    let a = term();
    while (peek() === "+" || peek() === "-") {
      const op = take();
      const l = a;
      const r = term();
      a = op === "+" ? (v) => l(v) + r(v) : (v) => l(v) - r(v);
    }
    return a;
  }
  let out;
  if (peek() === "[") {
    take("[");
    const items = [expr()];
    while (peek() === ",") {
      take(",");
      items.push(expr());
    }
    take("]");
    out = (v) => items.map((f) => f(v));
  } else out = expr();
  if (i !== toks.length) throw new Error("Invalid expression.");
  return (width, height, dpr) => out([width, height, dpr]);
}

export function glLoaded() {
  return !!(window.echarts && window.echarts.__kalqGl);
}

function injectInline(code) {
  window.__kalqGlExpr = compileSizeExpr;
  const s = document.createElement("script");
  s.textContent = code.replace(EXPR_CALL, "window.__kalqGlExpr(t[1])");
  document.head.appendChild(s);
}

/** Resolve once echarts-gl has registered itself (no-op when already loaded). */
export function ensureGl() {
  if (glLoaded()) return Promise.resolve(true);
  if (pending) return pending;
  pending = fetch("/vendor/echarts-gl.min.js")
    .then((r) => {
      if (!r.ok) throw new Error(`HTTP ${r.status}`);
      return r.text();
    })
    .then((code) => {
      injectInline(code); // inline scripts are allowed by the CSP; eval is not
      if (!window.echarts) throw new Error("ECharts is not loaded");
      window.echarts.__kalqGl = true;
      return true;
    })
    .catch((err) => {
      pending = null;
      throw new Error(`Could not load the 3D renderer (echarts-gl): ${err.message}`);
    });
  return pending;
}
