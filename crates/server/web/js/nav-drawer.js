// Phone and tablet navigation: below the drawer breakpoint the workspace sidebar (tables, saved
// charts, dashboards) slides in over the page from the topbar's menu button instead of taking a
// permanent column. CSS (responsive.css) does the layout from `body.nav-open`; this module keeps
// the state, ARIA and focus right. `createDrawer` makes no DOM queries of its own beyond the
// elements it is given, so it is unit-tested in node with fakes.
//
// While open the drawer is modal: the sidebar is a labelled dialog (aria-modal), the rest of the
// page is `inert` and `aria-hidden`, Tab and Shift+Tab cycle inside the drawer, and closing it
// returns focus to the menu button (or, after choosing an item, to the view that item opened).

/** Width (px) at and below which the sidebar is a drawer. Keep in step with responsive.css. */
export const DRAWER_MAX = 960;

/** Focusable controls, for the drawer's Tab cycle. */
export const FOCUSABLE =
  'a[href], button:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), ' +
  'textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/** Where focus lands when the drawer opens, best first (each is its own query, so the order here
 * wins, not the order in the page). */
export const OPEN_FOCUS_ORDER = [".nav-item.active", ".nav-item", "#nav-close"];

/**
 * @param {{body: Element, toggle: HTMLElement, scrim?: HTMLElement, sidebar: HTMLElement,
 *          narrow: () => boolean, background?: () => Element[], land?: () => void}} els
 *   `background`: the page outside the drawer, made inert while it is open.
 *   `land`: moves focus into the page after an item was chosen.
 */
export function createDrawer({ body, toggle, scrim, sidebar, narrow, background = () => [], land }) {
  const isOpen = () => body.classList.contains("nav-open");

  function setModal(on) {
    if (on) {
      sidebar.setAttribute("role", "dialog");
      sidebar.setAttribute("aria-modal", "true");
    } else {
      sidebar.removeAttribute?.("role");
      sidebar.removeAttribute?.("aria-modal");
    }
    for (const el of background()) {
      if (!el) continue;
      if (on) {
        el.setAttribute("inert", "");
        el.setAttribute("aria-hidden", "true");
      } else {
        el.removeAttribute("inert");
        el.removeAttribute("aria-hidden");
      }
    }
  }

  function focusables() {
    const all = sidebar.querySelectorAll?.(FOCUSABLE) ?? [];
    return [...all].filter((el) => !el.closest?.("[hidden]") && el.getClientRects?.().length !== 0);
  }

  function set(open, { restoreFocus = true } = {}) {
    const was = isOpen();
    const on = !!open && narrow();
    body.classList.toggle("nav-open", on);
    toggle.setAttribute("aria-expanded", on ? "true" : "false");
    toggle.setAttribute("aria-label", on ? "Close tables, charts and dashboards" : "Open tables, charts and dashboards");
    if (scrim) scrim.hidden = !on;
    if (on !== was) setModal(on);
    if (on && !was) {
      // Land on the current table (else the first item, else Close), never on whatever comes
      // first in the page order.
      let first = null;
      for (const sel of OPEN_FOCUS_ORDER) if ((first = sidebar.querySelector?.(sel))) break;
      first?.focus?.({ preventScroll: true });
    } else if (!on && was) {
      // The page is no longer inert here, so focus can go back into it.
      if (restoreFocus) toggle.focus?.({ preventScroll: true });
      else land?.();
    }
  }

  return {
    isOpen,
    open: () => set(true),
    close: (opts) => set(false, opts),
    toggle: () => set(!isOpen()),
    /** Re-check after a resize: a drawer left open on a phone closes when the window widens. */
    sync: () => {
      if (isOpen() && !narrow()) set(false, { restoreFocus: false });
    },
    /**
     * Keep Tab inside the open drawer. Returns true when it moved focus (the caller then
     * prevents the default).
     * @param {{key: string, shiftKey?: boolean}} ev @param {Element | null} active
     */
    trapTab(ev, active) {
      if (ev.key !== "Tab" || !isOpen()) return false;
      const items = focusables();
      if (!items.length) return false;
      const first = items[0];
      const last = items[items.length - 1];
      const inside = !!active && (sidebar === active || sidebar.contains?.(active));
      let next = null;
      if (!inside) next = ev.shiftKey ? last : first;
      else if (ev.shiftKey && active === first) next = last;
      else if (!ev.shiftKey && active === last) next = first;
      if (!next) return false;
      next.focus?.();
      return true;
    },
  };
}

/**
 * The drawer's key handling, for a capture-phase `keydown` listener on the document so it runs
 * before the app's own (bubbling) shortcuts. Escape closes the drawer and stops the event there;
 * Tab cycles inside. While a `<dialog>` is open both keys belong to the dialog, so the drawer
 * steps aside (no Escape close, no Tab trap pulling focus out of the dialog).
 * @param {ReturnType<typeof createDrawer>} drawer @param {Document} doc
 */
export function drawerKeydown(drawer, doc) {
  return (ev) => {
    if (!drawer.isOpen()) return;
    if (doc.querySelector("dialog[open]")) return;
    if (ev.key === "Escape") {
      ev.preventDefault();
      ev.stopImmediatePropagation();
      drawer.close();
    } else if (ev.key === "Tab" && drawer.trapTab(ev, doc.activeElement)) {
      ev.preventDefault();
    }
  };
}

/**
 * Wire the drawer into the page: menu button, Close, scrim, Escape, Tab, choosing an item, and
 * resizes.
 * @param {Document} doc
 * @param {Window} win
 */
export function installDrawer(doc, win) {
  const toggle = doc.getElementById("nav-toggle");
  const sidebar = doc.getElementById("sidebar");
  if (!toggle || !sidebar) return null;
  const mq = win.matchMedia(`(max-width: ${DRAWER_MAX}px)`);
  const drawer = createDrawer({
    body: doc.body,
    toggle,
    scrim: doc.getElementById("nav-scrim"),
    sidebar,
    narrow: () => mq.matches,
    // The page behind the scrim (toasts stay outside it, so they are still announced).
    background: () => [doc.querySelector(".main-area")],
    // After choosing a table, chart or dashboard, focus the view it opened (once the app has
    // switched to it), so keyboard users are not left on a hidden drawer item.
    land: () =>
      win.setTimeout(() => {
        const panel = doc.querySelector(".tab-panel.active");
        if (!panel) return;
        if (!panel.hasAttribute("tabindex")) panel.setAttribute("tabindex", "-1");
        panel.focus({ preventScroll: true });
      }, 0),
  });
  toggle.addEventListener("click", () => drawer.toggle());
  doc.getElementById("nav-scrim")?.addEventListener("click", () => drawer.close());
  doc.getElementById("nav-close")?.addEventListener("click", () => drawer.close());
  doc.addEventListener("keydown", drawerKeydown(drawer, doc), true);
  // Opening a table, chart or dashboard (or starting a new one) is the end of the trip.
  sidebar.addEventListener("click", (ev) => {
    if (ev.target.closest?.(".nav-item, .tw-new-btn, .dash-new-btn")) drawer.close({ restoreFocus: false });
  });
  mq.addEventListener?.("change", () => drawer.sync());
  return drawer;
}
