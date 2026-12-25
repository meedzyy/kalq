// Tiny anchored popover: one open at a time, closes on outside click / Escape, keyboard friendly.

let current = null;

export function closePopover() {
  if (!current) return;
  current.el.remove();
  document.removeEventListener("mousedown", current.onDown, true);
  document.removeEventListener("keydown", current.onKey, true);
  current.anchor.setAttribute("aria-expanded", "false");
  const done = current.onClose;
  current = null;
  if (done) done();
}

export function isPopoverOpen(anchor) {
  return !!current && current.anchor === anchor;
}

/** Open a popover under `anchor`. `build(el, close)` fills the element. Toggles when already open. */
export function openPopover(anchor, build, { className = "", label = "Options", onClose, align = "left" } = {}) {
  if (isPopoverOpen(anchor)) {
    closePopover();
    return null;
  }
  closePopover();
  const el = document.createElement("div");
  el.className = `kpop ${className}`.trim();
  el.setAttribute("role", "dialog");
  el.setAttribute("aria-label", label);
  document.body.appendChild(el);
  build(el, closePopover);
  const place = () => {
    const r = anchor.getBoundingClientRect();
    const w = el.offsetWidth;
    let left = align === "right" ? r.right - w : r.left;
    left = Math.max(8, Math.min(left, window.innerWidth - w - 8));
    let top = r.bottom + 6;
    const h = el.offsetHeight;
    if (top + h > window.innerHeight - 8) top = Math.max(8, r.top - h - 6);
    el.style.left = `${left}px`;
    el.style.top = `${top}px`;
  };
  place();
  const onDown = (ev) => {
    if (el.contains(ev.target) || anchor.contains(ev.target)) return;
    closePopover();
  };
  const onKey = (ev) => {
    if (ev.key === "Escape") {
      closePopover();
      anchor.focus();
    }
  };
  document.addEventListener("mousedown", onDown, true);
  document.addEventListener("keydown", onKey, true);
  anchor.setAttribute("aria-expanded", "true");
  current = { el, anchor, onDown, onKey, onClose };
  const first = el.querySelector("input, select, button, textarea");
  if (first) first.focus({ preventScroll: true });
  return el;
}

/** Small form helpers used by the builder popovers. */
export function row(labelText, control, hint) {
  const r = document.createElement("label");
  r.className = "kpop-row";
  const l = document.createElement("span");
  l.className = "kpop-label";
  l.textContent = labelText;
  r.append(l, control);
  if (hint) r.title = hint;
  return r;
}

export function section(title) {
  const h = document.createElement("div");
  h.className = "kpop-section";
  h.textContent = title;
  return h;
}

export function selectEl(options, value, onChange, aria) {
  const s = document.createElement("select");
  s.className = "select select-sm";
  if (aria) s.setAttribute("aria-label", aria);
  for (const o of options) {
    const [v, t] = Array.isArray(o) ? o : [o, o];
    const opt = document.createElement("option");
    opt.value = v;
    opt.textContent = t;
    s.appendChild(opt);
  }
  s.value = value ?? options[0]?.[0] ?? options[0];
  s.addEventListener("change", () => onChange(s.value));
  return s;
}

export function numberEl(value, onChange, { min, max, step, placeholder } = {}, aria) {
  const i = document.createElement("input");
  i.type = "number";
  i.className = "input input-sm";
  if (min !== undefined) i.min = min;
  if (max !== undefined) i.max = max;
  if (step !== undefined) i.step = step;
  if (placeholder) i.placeholder = placeholder;
  if (aria) i.setAttribute("aria-label", aria);
  i.value = value ?? "";
  i.addEventListener("input", () => onChange(i.value === "" ? undefined : Number(i.value)));
  return i;
}

export function textEl(value, onChange, placeholder, aria) {
  const i = document.createElement("input");
  i.type = "text";
  i.className = "input input-sm";
  if (placeholder) i.placeholder = placeholder;
  if (aria) i.setAttribute("aria-label", aria);
  i.value = value ?? "";
  i.addEventListener("input", () => onChange(i.value));
  return i;
}

export function checkEl(value, onChange, aria) {
  const c = document.createElement("input");
  c.type = "checkbox";
  c.checked = !!value;
  if (aria) c.setAttribute("aria-label", aria);
  c.addEventListener("change", () => onChange(c.checked));
  return c;
}
