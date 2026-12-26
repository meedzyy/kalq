// Session token management, API fetch wrappers, and shared UI utilities.

import { parseExact } from "./exact-json.js";

const TOKEN_KEY = "kalq-studio-token";

function initToken() {
  const params = new URLSearchParams(window.location.search);
  const urlToken = params.get("token");
  if (urlToken) {
    try {
      sessionStorage.setItem(TOKEN_KEY, urlToken);
    } catch (_) {}
    params.delete("token");
    const clean = params.toString();
    const nextUrl = window.location.pathname + (clean ? "?" + clean : "") + window.location.hash;
    window.history.replaceState({}, "", nextUrl);
    return urlToken;
  }
  try {
    return sessionStorage.getItem(TOKEN_KEY) || "";
  } catch (_) {
    return "";
  }
}

export const SESSION_TOKEN = initToken();

export async function apiFetch(path, options = {}) {
  const headers = new Headers(options.headers || {});
  headers.set("x-kalq-token", SESSION_TOKEN);
  if (options.body && !(options.body instanceof FormData) && !headers.has("content-type")) {
    headers.set("content-type", "application/json");
  }
  const res = await fetch(path, { ...options, headers });
  const text = await res.text();
  let json;
  try {
    json = parseExact(text);
  } catch (_) {
    throw new Error(`HTTP ${res.status}: ${text.slice(0, 200)}`);
  }
  if (!res.ok || !json.ok) {
    const code = json?.error?.code || "error";
    const rawMsg = json?.error?.message || `Request failed (${res.status})`;
    const msg =
      res.status === 401 || code === "unauthorized"
        ? "This session link has expired — reopen Kalq Studio from the terminal."
        : rawMsg;
    const err = new Error(msg);
    err.code = code;
    throw err;
  }
  return json.data;
}

export async function apiDownload(path, options = {}, fallbackFilename = "download") {
  const headers = new Headers(options.headers || {});
  headers.set("x-kalq-token", SESSION_TOKEN);
  if (options.body && !headers.has("content-type")) {
    headers.set("content-type", "application/json");
  }
  const res = await fetch(path, { ...options, headers });
  if (!res.ok) {
    let msg = `Download failed (${res.status})`;
    let code;
    try {
      const j = await res.json();
      if (j?.error?.message) msg = j.error.message;
      code = j?.error?.code;
    } catch (_) {}
    const err = new Error(msg);
    if (code) err.code = code;
    throw err;
  }
  const blob = await res.blob();
  const cd = res.headers.get("content-disposition") || "";
  const match = cd.match(/filename="([^"]+)"/);
  const filename = match ? match[1] : fallbackFilename;
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export function debounce(fn, ms = 180) {
  let timer = null;
  return (...args) => {
    clearTimeout(timer);
    timer = setTimeout(() => fn(...args), ms);
  };
}

export function isNumericType(ty = "") {
  const u = String(ty).toUpperCase();
  return /INT|DOUBLE|FLOAT|DECIMAL|NUMERIC|REAL|BIGINT|SMALLINT|TINYINT|HUGEINT/.test(u);
}

export function formatCell(val, numeric = false) {
  if (val === null || val === undefined) return "";
  if (typeof val === "number") {
    if (!Number.isFinite(val)) return String(val);
    return Number.isInteger(val) ? val.toLocaleString() : val.toLocaleString(undefined, { maximumFractionDigits: 4 });
  }
  if (numeric && typeof val === "string" && val !== "" && !Number.isNaN(Number(val))) {
    return val;
  }
  if (typeof val === "object") return JSON.stringify(val);
  return String(val);
}

/** Same rules as the server's chart-name validator: letters, digits, '_' and '-'. */
export function validChartName(name) {
  return name.length > 0 && /^[\p{L}\p{N}_-]+$/u.test(name);
}

/** A valid chart name derived from a human title ("Revenue by Region" -> "Revenue-by-Region"). */
export function slugifyChartName(text) {
  return String(text)
    .trim()
    .replace(/[^\p{L}\p{N}_-]+/gu, "-")
    .replace(/-+/g, "-")
    .replace(/^-|-$/g, "");
}

/** Display-only number formatting from a saved/suggested column format. */
export function formatWith(val, fmt) {
  if (typeof val !== "number" || !Number.isFinite(val) || !fmt) return null;
  const thousands = fmt.thousands !== false;
  try {
    if (fmt.kind === "currency") {
      const d = fmt.decimals ?? 2;
      return new Intl.NumberFormat(undefined, {
        style: "currency",
        currency: (fmt.currency || "USD").toUpperCase(),
        minimumFractionDigits: d,
        maximumFractionDigits: d,
        useGrouping: thousands,
      }).format(val);
    }
    if (fmt.kind === "percent") {
      const d = fmt.decimals ?? 1;
      return new Intl.NumberFormat(undefined, {
        style: "percent",
        minimumFractionDigits: d,
        maximumFractionDigits: d,
        useGrouping: thousands,
      }).format(val);
    }
    const o = { useGrouping: thousands };
    if (fmt.decimals !== undefined && fmt.decimals !== null) {
      o.minimumFractionDigits = fmt.decimals;
      o.maximumFractionDigits = fmt.decimals;
    } else {
      o.maximumFractionDigits = 4;
    }
    return new Intl.NumberFormat(undefined, o).format(val);
  } catch (_) {
    return null;
  }
}

export function isDarkTheme() {
  const meta = document.querySelector('meta[name="color-scheme"]');
  const content = meta ? meta.content : "light dark";
  if (content === "dark") return true;
  if (content === "light") return false;
  return window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches;
}

export function toast(message, kind = "info") {
  const container = document.getElementById("toast-container");
  if (!container) return null;
  while (container.children.length >= 3) {
    container.firstElementChild?.remove();
  }
  const el = document.createElement("div");
  el.className = `toast ${kind}`;
  el.textContent = message;
  container.appendChild(el);
  setTimeout(() => el.remove(), 3600);
  return el;
}

/** Global error boundary: uncaught errors show a friendly banner instead of a silent blank pane. */
export function installErrorBoundary() {
  const show = (raw) => {
    const box = document.getElementById("app-error");
    if (!box) return;
    const msg = String(raw?.message || raw || "unknown error").slice(0, 200);
    box.hidden = false;
    box.textContent = "";
    const t = document.createElement("span");
    t.textContent = `Something went wrong displaying this view (${msg}). Your data and project files are untouched. `;
    const reload = document.createElement("button");
    reload.type = "button";
    reload.className = "btn btn-secondary btn-sm";
    reload.textContent = "Reload";
    reload.addEventListener("click", () => window.location.reload());
    const close = document.createElement("button");
    close.type = "button";
    close.className = "btn btn-ghost btn-sm";
    close.textContent = "Dismiss";
    close.addEventListener("click", () => (box.hidden = true));
    box.append(t, reload, close);
    console.error("Kalq Studio error boundary:", raw);
  };
  window.addEventListener("error", (ev) => {
    if (ev.message && /ResizeObserver loop/.test(ev.message)) return;
    show(ev.error || ev.message);
  });
  window.addEventListener("unhandledrejection", (ev) => show(ev.reason));
}
