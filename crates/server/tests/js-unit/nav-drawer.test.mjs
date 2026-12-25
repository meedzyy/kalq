// on phones and tablets the workspace sidebar is a drawer opened from the topbar.
import { describe, it } from "node:test";
import assert from "node:assert/strict";

import { createDrawer, DRAWER_MAX } from "../../web/js/nav-drawer.js";

function fakeEl(name) {
  const classes = new Set();
  const attrs = {};
  return {
    name,
    hidden: true,
    focused: 0,
    classList: {
      contains: (c) => classes.has(c),
      toggle: (c, on) => (on ? classes.add(c) : classes.delete(c)),
    },
    setAttribute: (k, v) => (attrs[k] = String(v)),
    getAttribute: (k) => attrs[k],
    removeAttribute: (k) => delete attrs[k],
    focus() {
      this.focused += 1;
    },
  };
}

function setup(narrow = true) {
  const first = fakeEl("first");
  const els = { body: fakeEl("body"), toggle: fakeEl("toggle"), scrim: fakeEl("scrim"), sidebar: { ...fakeEl("sidebar"), querySelector: () => first } };
  const state = { narrow };
  const d = createDrawer({ ...els, narrow: () => state.narrow });
  return { d, els, first, state };
}

describe("nav drawer", () => {
  it("opens on narrow screens with ARIA, scrim and focus inside", () => {
    const { d, els, first } = setup();
    d.toggle();
    assert.equal(d.isOpen(), true);
    assert.equal(els.body.classList.contains("nav-open"), true);
    assert.equal(els.toggle.getAttribute("aria-expanded"), "true");
    assert.match(els.toggle.getAttribute("aria-label"), /^Close/);
    assert.equal(els.scrim.hidden, false);
    assert.equal(first.focused, 1);
  });
  it("closes back to the menu button", () => {
    const { d, els } = setup();
    d.open();
    d.close();
    assert.equal(d.isOpen(), false);
    assert.equal(els.toggle.getAttribute("aria-expanded"), "false");
    assert.equal(els.scrim.hidden, true);
    assert.equal(els.toggle.focused, 1);
    d.open();
    d.close({ restoreFocus: false });
    assert.equal(els.toggle.focused, 1, "choosing an item keeps focus on what it opened");
  });
  it("never opens on wide screens and closes when the window widens", () => {
    const { d, state } = setup(false);
    d.open();
    assert.equal(d.isOpen(), false);
    state.narrow = true;
    d.open();
    state.narrow = false;
    d.sync();
    assert.equal(d.isOpen(), false);
  });
  it("covers tablets and phones", () => {
    assert.ok(DRAWER_MAX >= 820 && DRAWER_MAX < 1024);
  });
});

// ---- the open drawer is modal (focus order, Tab cycle, inert page, Escape).
import * as drawerMod from "../../web/js/nav-drawer.js";

/** A fake element whose `querySelector` behaves like the DOM: the first element in page order
 * that matches any selector of the list (not the first selector that matches). */
function domEl(name, sels = []) {
  const el = fakeEl(name);
  const attrs = {};
  el.sels = new Set(sels);
  el.setAttribute = (k, v) => (attrs[k] = String(v));
  el.getAttribute = (k) => attrs[k];
  el.removeAttribute = (k) => delete attrs[k];
  el.hasAttribute = (k) => k in attrs;
  el.focus = function () {
    this.focused += 1;
    focusState.active = this;
  };
  return el;
}
const focusState = { active: null };

function modalSetup() {
  focusState.active = null;
  const close = domEl("close", ["#nav-close", "button"]);
  const plugins = domEl("plugins", ["button"]);
  const active = domEl("active", [".nav-item.active", ".nav-item", "button"]);
  const other = domEl("other", [".nav-item", "button"]);
  const order = [close, plugins, active, other];
  const sidebar = domEl("sidebar");
  sidebar.querySelector = (list) => order.find((e) => list.split(",").some((s) => e.sels.has(s.trim()))) ?? null;
  sidebar.querySelectorAll = () => order;
  sidebar.contains = (e) => order.includes(e);
  const main = domEl("main");
  const toggle = domEl("toggle");
  const landed = [];
  const d = drawerMod.createDrawer({
    body: fakeEl("body"),
    toggle,
    scrim: fakeEl("scrim"),
    sidebar,
    narrow: () => true,
    background: () => [main],
    land: () => landed.push("main"),
  });
  return { d, close, plugins, active, other, sidebar, main, toggle, landed };
}

describe("nav drawer is modal while open", () => {
  it("lands on the current table, not on the first control in page order", () => {
    const { d, active, close } = modalSetup();
    d.open();
    assert.equal(focusState.active, active);
    assert.equal(close.focused, 0);
  });
  it("marks the drawer as a modal dialog and the page behind it inert and hidden", () => {
    const { d, sidebar, main } = modalSetup();
    d.open();
    assert.equal(sidebar.getAttribute("role"), "dialog");
    assert.equal(sidebar.getAttribute("aria-modal"), "true");
    assert.equal(main.hasAttribute("inert"), true);
    assert.equal(main.getAttribute("aria-hidden"), "true");
    d.close();
    assert.equal(main.hasAttribute("inert"), false);
    assert.equal(main.hasAttribute("aria-hidden"), false);
    assert.equal(sidebar.hasAttribute("aria-modal"), false);
  });
  it("cycles Tab and Shift+Tab inside the drawer", () => {
    const { d, close, other, main } = modalSetup();
    d.open();
    assert.equal(d.trapTab({ key: "Tab" }, other), true);
    assert.equal(focusState.active, close);
    assert.equal(d.trapTab({ key: "Tab", shiftKey: true }, close), true);
    assert.equal(focusState.active, other);
    assert.equal(d.trapTab({ key: "Tab" }, main), true, "focus outside comes back in");
    assert.equal(focusState.active, close);
    assert.equal(d.trapTab({ key: "Tab" }, close), false, "the browser moves within the drawer");
    d.close();
    assert.equal(d.trapTab({ key: "Tab" }, other), false, "closed: no trap");
  });
  it("returns focus to the menu button, or to the opened view after choosing an item", () => {
    const { d, toggle, landed } = modalSetup();
    d.open();
    d.close();
    assert.equal(focusState.active, toggle);
    d.open();
    d.close({ restoreFocus: false });
    assert.deepEqual(landed, ["main"]);
  });
});

describe("drawer keys", () => {
  const ev = (key, extra = {}) => {
    const e = { key, prevented: 0, stopped: 0, ...extra };
    e.preventDefault = () => (e.prevented += 1);
    e.stopImmediatePropagation = () => (e.stopped += 1);
    return e;
  };
  it("Escape closes the drawer and stops the app's own Escape handling", () => {
    const { d } = modalSetup();
    const onKey = drawerMod.drawerKeydown(d, { querySelector: () => null, activeElement: null });
    d.open();
    const e = ev("Escape");
    onKey(e);
    assert.equal(d.isOpen(), false);
    assert.equal(e.stopped, 1);
    assert.equal(e.prevented, 1);
    const e2 = ev("Escape");
    onKey(e2);
    assert.equal(e2.stopped, 0, "closed: Escape goes to the app as before");
  });
  it("leaves Escape to an open dialog", () => {
    const { d } = modalSetup();
    const onKey = drawerMod.drawerKeydown(d, { querySelector: (s) => (s === "dialog[open]" ? {} : null), activeElement: null });
    d.open();
    const e = ev("Escape");
    onKey(e);
    assert.equal(d.isOpen(), true);
    assert.equal(e.stopped, 0);
  });
  it("leaves Tab to an open dialog (no trap pulling focus back into the drawer)", () => {
    // same guard as Escape.
    const { d, other } = modalSetup();
    const dialogBtn = domEl("dialog-button");
    const onKey = drawerMod.drawerKeydown(d, {
      querySelector: (s) => (s === "dialog[open]" ? {} : null),
      get activeElement() { return focusState.active; },
    });
    d.open();
    dialogBtn.focus();
    for (const e of [ev("Tab"), ev("Tab", { shiftKey: true })]) {
      onKey(e);
      assert.equal(e.prevented, 0, "the browser moves focus inside the dialog");
      assert.equal(focusState.active, dialogBtn, "focus stays in the dialog");
    }
    assert.equal(other.focused, 0);
    assert.equal(d.isOpen(), true);
  });
  it("Tab at the end of the drawer wraps to the start", () => {
    const { d, other, close } = modalSetup();
    const onKey = drawerMod.drawerKeydown(d, { querySelector: () => null, get activeElement() { return focusState.active; } });
    d.open();
    other.focus();
    const e = ev("Tab");
    onKey(e);
    assert.equal(e.prevented, 1);
    assert.equal(focusState.active, close);
  });
});
