// Studio bridge to the shared dashboard runtime in dash-offline.js (a classic script so the server can
// inline it into offline exports). Importing it for its side effect defines globalThis.KalqOffline.

import "./dash-offline.js";

const K = globalThis.KalqOffline;
export const core = K.core;
export const ui = K.ui;

/** Inject the shared component styles once (Studio CSP allows inline styles). */
export function ensureStyles() {
  if (document.getElementById("kq-components-css")) return;
  const s = document.createElement("style");
  s.id = "kq-components-css";
  s.textContent = K.css.components;
  document.head.append(s);
}
