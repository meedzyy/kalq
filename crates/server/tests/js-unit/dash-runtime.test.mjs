// Shared dashboard runtime (web/js/dash-offline.js): parameters, on_click, offline state keys,
// client_multi filtering, rank/gallery helpers and their DOM builders (on a tiny fake DOM).
import { describe, it } from "node:test";
import assert from "node:assert/strict";

import "../../web/js/dash-offline.js";

const { core, ui } = globalThis.KalqOffline;

const DEFS = core.normParams([
  { id: "year", label: "Year", kind: "select", values: [2023, 2024, 2025], default: "last", play: true },
  {
    id: "metric",
    label: "Indicator",
    kind: "select",
    options: [
      { label: "Nominal GDP", value: "gdp_usd/1e9", format: { prefix: "$", suffix: "B", decimals: 1 } },
      { label: "Inflation", value: "inflation", format: { suffix: "%", decimals: 2 } },
    ],
    default: "gdp_usd/1e9",
  },
  { id: "country", label: "Economy", kind: "select", options: [{ label: "Germany", value: "DEU" }, { label: "United States", value: "USA" }, { label: "Japan", value: "JPN" }], default: "USA" },
  { id: "countries", label: "Economies", kind: "multi", values: ["United States", "China", "Australia", "Japan"], default: ["United States", "China"], max: 3 },
  { id: "mode", label: "Show", kind: "select", options: [{ label: "Absolute", value: 0 }, { label: "Change", value: 1 }], default: 0 },
]);

describe("parameter state", () => {
  it("resolves defaults, including first/last", () => {
    const s = core.paramState(DEFS, null);
    assert.deepEqual(s, { year: 2025, metric: "gdp_usd/1e9", country: "USA", countries: ["United States", "China"], mode: 0 });
  });
  it("coerces to allowed values: labels map to values, unknown falls back, multi honours max", () => {
    const d = (id) => DEFS.find((x) => x.id === id);
    assert.equal(core.coerceParam(d("country"), "Germany"), "DEU");
    assert.equal(core.coerceParam(d("country"), "germany"), "DEU");
    assert.equal(core.coerceParam(d("country"), "Atlantis"), "USA");
    assert.equal(core.coerceParam(d("year"), "2024"), 2024);
    assert.deepEqual(core.coerceParam(d("countries"), ["Japan", "Japan", "Mars", "China", "Australia", "United States"]), ["Japan", "China", "Australia"]);
    assert.deepEqual(core.coerceParam(d("countries"), "China"), ["China"]);
  });
  it("round-trips through the URL form, which only carries non-defaults", () => {
    const s = { ...core.paramState(DEFS, null), year: 2023, countries: ["Japan"] };
    const enc = core.encodeParams(s, DEFS);
    assert.deepEqual(JSON.parse(enc), { year: 2023, countries: ["Japan"] });
    assert.deepEqual(core.decodeParams(enc, DEFS), s);
    assert.equal(core.encodeParams(core.paramState(DEFS, null), DEFS), "");
    assert.deepEqual(core.decodeParams("{not json", DEFS), core.paramState(DEFS, null));
    // values that are no longer allowed are dropped back to defaults
    assert.equal(core.decodeParams(JSON.stringify({ year: 1900 }), DEFS).year, 2025);
  });
  it("substitutes {{id}}, {{id.value}} and {{id.label}}; unknown ids stay", () => {
    const s = core.paramState(DEFS, { country: "DEU" });
    assert.equal(core.substitute("{{country.label}} ({{country}}) {{ year }} {{nope}}", s, DEFS), "Germany (DEU) 2025 {{nope}}");
    assert.equal(core.substitute("{{metric.label}} / {{countries.label}}", s, DEFS), "Nominal GDP / United States, China");
    assert.equal(core.substitute(42, s, DEFS), 42);
  });
  it("finds the parameters a page uses; a drill's set belongs to the target page", () => {
    const page = { id: "overview", tiles: [{ id: "k", kind: "kpi", sql: "WHERE year = {{year}}", on_click: { set: "metric", value: "inflation" } }, { id: "m", kind: "chart", title: "{{metric.label}}", on_click: { drill: "profile", set: "country", from: "name" } }, { id: "about", kind: "text", modal: true, markdown: "{{mode.label}}" }] };
    assert.deepEqual(core.paramsForPage(page, DEFS).map((d) => d.id), ["year", "metric"]);
  });
  it("uses the selected option's format when the tile has none", () => {
    const s = core.paramState(DEFS, { metric: "inflation" });
    assert.deepEqual(core.formatFor({ kind: "rank", sql: "SELECT {{metric}}" }, {}, DEFS, s), { suffix: "%", decimals: 2 });
    assert.deepEqual(core.formatFor({ kind: "rank", format: { suffix: " t" } }, {}, DEFS, s), { suffix: " t" });
  });
  it("finds a hero heading tile and splits it", () => {
    const page = { columns: 12, tiles: [{ id: "h", kind: "text", x: 0, y: 0, w: 12, h: 1, markdown: "## World economy\nExplore 217 economies." }] };
    assert.equal(core.heroTile(page).id, "h");
    assert.deepEqual(core.heroParts(page.tiles[0].markdown), { title: "World economy", body: "Explore 217 economies." });
    assert.equal(core.heroTile({ columns: 12, tiles: [{ kind: "text", x: 0, y: 0, w: 6, markdown: "## Half" }] }), null);
  });
});

describe("on_click resolution", () => {
  it("sets a fixed value", () => {
    assert.deepEqual(core.resolveClick({ set: "metric", value: "inflation" }, { name: "Median inflation" }, DEFS), { set: "metric", value: "inflation", drill: null, multi: false });
  });
  it("takes the clicked name and maps labels to option values; drills", () => {
    assert.deepEqual(core.resolveClick({ drill: "profile", set: "country", from: "name" }, { name: "Germany" }, DEFS), { set: "country", value: "DEU", drill: "profile", multi: false });
  });
  it("reads a field from the clicked row (case-insensitive) or the rank sub", () => {
    assert.equal(core.resolveClick({ set: "country", from: "Code" }, { name: "Japan", row: { Economy: "Japan", code: "JPN" } }, DEFS).value, "JPN");
    assert.equal(core.resolveClick({ drill: "profile", set: "country", from: "sub" }, { name: "Japan", row: { label: "Japan", sub: "JPN" } }, DEFS).value, "JPN");
  });
  it("maps encoding fields to the mark (x/geo -> name, color -> series)", () => {
    const fields = { x: "year", color: "country", geo: "iso3" };
    assert.equal(core.datumValue("country", { name: "2020", series: "Japan", fields }), "Japan");
    assert.equal(core.datumValue("iso3", { name: "DEU", fields }), "DEU");
  });
  it("ignores values a parameter does not allow, but still drills", () => {
    assert.equal(core.resolveClick({ set: "country", from: "name" }, { name: "Atlantis" }, DEFS), null);
    assert.deepEqual(core.resolveClick({ drill: "profile", set: "country", from: "name" }, { name: "Atlantis" }, DEFS), { set: null, value: undefined, drill: "profile", multi: false });
    assert.equal(core.resolveClick(null, { name: "x" }, DEFS), null);
    assert.equal(core.resolveClick({}, { name: "x" }, DEFS), null);
  });
  it("adds to multi parameters, replacing the last one at max", () => {
    let s = core.paramState(DEFS, null);
    s = core.applyClick(s, core.resolveClick({ set: "countries", from: "name" }, { name: "Japan" }, DEFS), DEFS);
    assert.deepEqual(s.countries, ["United States", "China", "Japan"]);
    s = core.applyClick(s, { set: "countries", value: "Australia" }, DEFS);
    assert.deepEqual(s.countries, ["United States", "China", "Australia"]);
    s = core.applyClick(s, { set: "countries", value: "China" }, DEFS);
    assert.deepEqual(s.countries, ["United States", "China", "Australia"]);
  });
});

describe("offline snapshots", () => {
  it("state key is JSON.stringify of dep values in deps order", () => {
    const vals = { year: 2025, countries: ["Japan", "China"], region: [] };
    const deps = ["countries", "year", "region"];
    assert.equal(core.stateKey(deps, (id) => vals[id]), JSON.stringify(deps.map((id) => vals[id])));
    assert.equal(core.stateKey(deps, (id) => vals[id]), '[["Japan","China"],2025,[]]');
    assert.equal(core.stateKey(["missing"], () => undefined), "[null]");
    assert.equal(core.stateKey([], () => 1), "[]");
  });
  it("looks up exact states and falls back to the first one", () => {
    const entry = { deps: ["year"], states: { "[2024]": { kpi: { value: 1 } }, "[2025]": { kpi: { value: 2 } } } };
    assert.deepEqual(core.lookupState(entry, () => 2025), { res: { kpi: { value: 2 } }, exact: true, key: "[2025]" });
    const miss = core.lookupState(entry, () => 1990);
    assert.equal(miss.exact, false);
    assert.equal(miss.res.kpi.value, 1);
    const unset = { deps: ["region"], states: { "[[]]": { ok: 1 } } };
    assert.equal(core.lookupState(unset, () => null).res.ok, 1);
    assert.equal(core.lookupState(null, () => 1).res, null);
  });
  it("client_multi by series keeps the selected series (labels or values), also in timeline frames", () => {
    const def = DEFS.find((d) => d.id === "country");
    const res = { client_multi: { param: "country", by: "series" }, option: { legend: { data: ["Germany", "Japan", "United States"] }, series: [{ name: "Germany" }, { name: "Japan" }, { name: "United States" }], baseOption: { series: [{ name: "Japan" }, { name: "Germany" }] }, options: [{ series: [{ name: "Germany" }, { name: "United States" }] }] } };
    const out = core.applyClientMulti(res, ["DEU", "United States"], def);
    assert.deepEqual(out.option.series.map((s) => s.name), ["Germany", "United States"]);
    assert.deepEqual(out.option.legend.data, ["Germany", "United States"]);
    assert.deepEqual(out.option.baseOption.series.map((s) => s.name), ["Germany"]);
    assert.deepEqual(out.option.options[0].series.map((s) => s.name), ["Germany", "United States"]);
    assert.equal(res.option.series.length, 3, "input is not mutated");
  });
  it("client_multi by rows filters tables (named or first column) and rank rows", () => {
    const res = { client_multi: { param: "countries", by: "rows", field: "Economy" }, table: { columns: ["Year", "Economy"], rows: [[2020, "Japan"], [2020, "China"], [2021, "japan"]] }, rank: { rows: [{ label: "Japan", value: 1 }, { label: "Peru", value: 2 }] } };
    const out = core.applyClientMulti(res, ["Japan"], DEFS.find((d) => d.id === "countries"));
    assert.deepEqual(out.table.rows, [[2020, "Japan"], [2021, "japan"]]);
    assert.equal(out.table.total, 2);
    assert.deepEqual(out.rank.rows.map((r) => r.label), ["Japan"]);
    assert.equal(core.applyClientMulti({ kpi: 1 }, ["x"]).kpi, 1, "untagged results pass through");
  });
  it("colours series in chip order", () => {
    const o = core.colorBySelection({ series: [{ name: "China" }, { name: "Japan" }] }, ["Japan", "China"]);
    assert.equal(o.series[0].lineStyle.color, core.PALETTE[1]);
    assert.equal(o.series[1].itemStyle.color, core.PALETTE[0]);
    const other = { series: [{ name: "Japan" }, { name: "Other" }] };
    assert.equal(core.colorBySelection(other, ["Japan"]), other);
  });
});

describe("formatting, rank, legend and gallery helpers", () => {
  it("formats numbers like Studio", () => {
    assert.equal(core.fmt(1234.567, { prefix: "$", suffix: "B", decimals: 1 }), "$1,234.6B");
    assert.equal(core.fmt(2.5, { kind: "percent" }), "2.5%");
    assert.equal(core.fmt(0.25, { kind: "percent", scale: "fraction" }), "25.0%");
    assert.equal(core.fmt(3_200_000), "3.2M");
    assert.equal(core.fmt(null), "–");
    assert.equal(core.fmt(7), "7");
  });
  it("rank model: limit, bar widths relative to the largest value, totals", () => {
    const m = core.rankModel({ rows: [{ label: "US", value: 30 }, { label: "CN", value: 15, sub: "CHN" }, { label: "DE", value: 5 }], total: 186 }, { limit: 2, format: { prefix: "$", decimals: 0 } });
    assert.equal(m.total, 186);
    assert.equal(m.rows.length, 2);
    assert.deepEqual(m.rows.map((r) => [r.n, r.label, r.text, Math.round(r.pct), r.sub]), [
      [1, "US", "$30", 100, ""],
      [2, "CN", "$15", 50, "CHN"],
    ]);
    assert.equal(core.rankModel(null).rows.length, 0);
  });
  it("legend model for quantile (piecewise) and continuous visualMaps", () => {
    const pw = core.legendModel({ visualMap: { type: "piecewise", pieces: [{ min: 10, max: 20, color: "#222" }, { min: 0, max: 10, color: "#111" }] }, series: [{ type: "map" }] }, { decimals: 0 });
    assert.equal(pw.type, "piecewise");
    assert.deepEqual(pw.items.map((i) => i.color), ["#111", "#222"]);
    assert.equal(pw.lo, "0");
    assert.equal(pw.hi, "20");
    const ct = core.legendModel({ visualMap: { min: 1, max: 9, inRange: { color: ["#fff", "#000"] } } }, {});
    assert.deepEqual(ct, { type: "continuous", colors: ["#fff", "#000"], lo: "1", hi: "9" });
    assert.equal(core.legendModel({ series: [] }), null);
    const prepped = core.mapPrep({ visualMap: { show: true }, series: [{ type: "map" }] });
    assert.equal(prepped.visualMap.show, false);
    assert.equal(prepped.series[0].roam, "move");
  });
  it("gallery: groups in order, filter by topic, query and bookmarks", () => {
    const items = [
      { name: "a", title: "Inflation map", group: "Prices", mark: "map" },
      { name: "b", title: "GDP growth", group: "GDP", mark: "line" },
      { name: "c", title: "Rates", group: "Prices", mark: "line" },
    ];
    assert.deepEqual(core.galleryGroups(items), ["Prices", "GDP"]);
    assert.deepEqual(core.filterGallery(items, { group: "Prices" }).map((i) => i.name), ["a", "c"]);
    assert.deepEqual(core.filterGallery(items, { query: "line prices" }).map((i) => i.name), ["c"]);
    assert.deepEqual(core.filterGallery(items, { onlySaved: true, saved: new Set(["b"]) }).map((i) => i.name), ["b"]);
    assert.deepEqual(core.toggleSaved(["a"], "b"), ["a", "b"]);
    assert.deepEqual(core.toggleSaved(["a", "b"], "a"), ["b"]);
  });
  it("search palette: pages first, values only when typing, drills wired", () => {
    const dash = { pages: [{ id: "overview", title: "Overview", tiles: [{ id: "map", kind: "chart", title: "Map", on_click: { drill: "profile", set: "country", from: "name" } }] }, { id: "profile", title: "Profile", hidden: true, tiles: [] }] };
    const items = core.searchItems({ dash, defs: DEFS, gallery: [{ name: "g", title: "Germany exports", group: "Trade" }], state: {} });
    assert.ok(!items.some((i) => i.kind === "page" && i.page === "profile"), "hidden pages are not listed");
    const empty = core.searchFilter(items, "", 50);
    assert.ok(empty.every((i) => ["page", "tile", "about"].includes(i.kind)));
    const ger = core.searchFilter(items, "germ", 50);
    assert.equal(ger[0].label, "Germany");
    assert.equal(ger[0].drill, "profile");
    assert.ok(ger.some((i) => i.kind === "chart"));
  });
  it("play steps forward and stops at the end", () => {
    assert.equal(core.nextPlay(0, 3), 1);
    assert.equal(core.nextPlay(2, 3), -1);
    assert.equal(core.nextPlay(0, 0), -1);
  });
});

describe("server contract details", () => {
  it("shows `labels` (second SQL column) while keeping values", () => {
    const [d] = core.normParams([{ id: "country", kind: "select", values: ["DEU", "USA"], labels: ["Germany", "United States"], default: "USA" }]);
    assert.deepEqual(d.options, [{ label: "Germany", value: "DEU" }, { label: "United States", value: "USA" }]);
    assert.equal(core.resolveClick({ set: "country", from: "name" }, { name: "Germany" }, [d]).value, "DEU");
    assert.equal(core.normParams([{ id: "y", values: { sql: "SELECT 1" } }])[0].sql, "SELECT 1");
  });
  it("accepts {drill} alone and {drill, set, value}", () => {
    const a = core.resolveClick({ drill: "profile" }, { name: "x" }, DEFS);
    assert.deepEqual([a.set, a.drill], [null, "profile"]);
    assert.deepEqual(core.resolveClick({ drill: "profile", set: "country", value: "JPN" }, {}, DEFS), { set: "country", value: "JPN", drill: "profile", multi: false });
  });
  it("legend reads gte/lt pieces and the data range", () => {
    const o = { visualMap: { type: "piecewise", pieces: [{ gte: 5, color: "#2" }, { lt: 5, color: "#1" }] }, series: [{ type: "map", data: [{ name: "A", value: 1 }, { name: "B", value: 9 }] }] };
    const m = core.legendModel(o, { decimals: 0 });
    assert.deepEqual(m.items.map((i) => i.color), ["#1", "#2"]);
    assert.deepEqual([m.lo, m.hi], ["1", "9"]);
  });
  it("drill pages offer View history / Add to comparison for a matching multi parameter", () => {
    const dash = { pages: [{ id: "compare", title: "Compare", tiles: [{ kind: "chart", sql: "IN {{countries}}" }] }, { id: "profile", hidden: true, back: true, tiles: [{ kind: "text", markdown: "## {{country.label}}" }] }] };
    const defs = core.normParams([
      { id: "country", kind: "select", values: ["JPN", "DEU"], labels: ["Japan", "Germany"], default: "JPN" },
      { id: "countries", kind: "multi", values: ["Germany", "Japan", "Peru"], default: ["Germany"], max: 2 },
    ]);
    const st = core.paramState(defs, null);
    const acts = core.pageActions(dash, dash.pages[1], defs, st);
    assert.deepEqual(acts.map((a) => [a.label, a.page, a.value]), [
      ["View history", "compare", ["Japan"]],
      ["Add to comparison", "compare", ["Germany", "Japan"]],
    ]);
    assert.equal(core.pageActions(dash, dash.pages[1], defs, { ...st, countries: ["Germany", "Peru"] })[1].label, "Replace last comparison");
    assert.equal(core.pageActions(dash, dash.pages[1], defs, { ...st, countries: ["Japan"] })[1].label, "Open comparison");
    assert.deepEqual(core.pageActions(dash, dash.pages[0], defs, st), []);
  });
  it("tile polish hides toolbox and slider zoom, drops raw axis names and compacts the legend", () => {
    const o = core.tilePolish({ toolbox: { show: true }, dataZoom: [{ type: "slider" }, { type: "inside" }], xAxis: { name: "year" }, yAxis: { name: "US$ billions" }, legend: {}, series: [{ type: "line", name: "A", data: new Array(30).fill(1) }, { type: "line", name: "B", data: [1] }] });
    assert.equal(o.toolbox.show, false);
    assert.deepEqual(o.dataZoom, [{ type: "inside" }]);
    assert.equal(o.xAxis.name, "");
    assert.equal(o.yAxis.name, "US$ billions");
    assert.equal(o.series[0].showSymbol, false);
    assert.equal(o.series[1].showSymbol, undefined);
    assert.equal(o.legend.left, 0);
  });
  it("small wording helpers", () => {
    assert.equal(core.singular("Economies"), "economy");
    assert.equal(core.singular("Countries"), "country");
    assert.equal(core.singular("Years"), "year");
    assert.equal(core.singular("Status"), "status");
    assert.ok(core.isYearCol("Year") && core.isYearCol("fiscal_year") && !core.isYearCol("Yearly revenue"));
  });
});

// ---------------------------------------------------------------- tiny fake DOM for the builders

class El {
  constructor(tag) {
    this.tagName = tag.toUpperCase();
    this.children = [];
    this.attrs = {};
    this.className = "";
    this._text = "";
    this.style = { setProperty: (k, v) => (this.style[k] = v) };
    this.listeners = {};
    this.innerHTML = "";
  }
  setAttribute(k, v) {
    this.attrs[k] = String(v);
  }
  removeAttribute(k) {
    delete this.attrs[k];
  }
  getAttribute(k) {
    return this.attrs[k] ?? null;
  }
  addEventListener(t, fn) {
    (this.listeners[t] ||= []).push(fn);
  }
  append(...kids) {
    for (const k of kids) this.children.push(typeof k === "string" ? { text: k } : k);
  }
  set textContent(v) {
    this._text = String(v);
    this.children = [];
  }
  get textContent() {
    return this._text + this.children.map((c) => (c instanceof El ? c.textContent : c.text || "")).join("");
  }
  get classList() {
    const self = this;
    return { contains: (c) => self.className.split(/\s+/).includes(c), toggle: () => {}, add: () => {} };
  }
  click() {
    (this.listeners.click || []).forEach((fn) => fn({ stopPropagation() {}, target: this }));
  }
  findAll(pred, out = []) {
    for (const c of this.children) if (c instanceof El) (pred(c) && out.push(c), c.findAll(pred, out));
    return out;
  }
}
globalThis.document = { createElement: (t) => new El(t), createElementNS: (_, t) => new El(t), createTextNode: (t) => ({ text: t, nodeType: 3 }) };
El.prototype.nodeType = 1;
const byClass = (root, c) => root.findAll((e) => e.className.split(/\s+/).includes(c));

describe("DOM builders", () => {
  it("rank list renders number, label, bar and value and fires onPick", () => {
    const picked = [];
    const m = core.rankModel({ rows: [{ label: "United States", value: 30.77 }, { label: "China", value: 19.5 }] }, { format: { prefix: "$", suffix: "T", decimals: 2 } });
    const el = ui.rankList(m, { clickable: true, selected: "China", onPick: (r) => picked.push(r.label) });
    const rows = byClass(el, "kq-rank-row");
    assert.equal(rows.length, 2);
    assert.equal(rows[0].tagName, "BUTTON");
    assert.equal(byClass(rows[0], "kq-rank-val")[0].textContent, "$30.77T");
    assert.equal(byClass(rows[1], "kq-track")[0].children[0].style.width, "63.4%");
    assert.ok(rows[1].className.includes(" on"));
    rows[1].click();
    assert.deepEqual(picked, ["China"]);
  });
  it("gallery renders topic tabs (plus Saved), cards and toggles bookmarks", () => {
    let saved = [];
    const store = { get: () => saved, set: (v) => (saved = v) };
    const opened = [];
    const items = [
      { name: "a", title: "Inflation map", group: "Prices", mark: "map" },
      { name: "b", title: "GDP growth", group: "GDP", mark: "line" },
    ];
    const g = ui.gallery({ items, store, onOpen: (it) => opened.push(it.name) });
    assert.deepEqual(byClass(g, "kq-gtab").map((t) => t.textContent), ["All topics", "Prices", "GDP", "Saved"]);
    const cards = byClass(g, "kq-gcard");
    assert.equal(cards.length, 2);
    assert.equal(byClass(cards[0], "kq-gmeta")[0].textContent, "Prices · map");
    byClass(cards[1], "kq-gstar")[0].click();
    assert.deepEqual(saved, ["b"]);
    assert.ok(byClass(g, "kq-gtab").some((t) => t.textContent === "Saved (1)"));
    byClass(g, "kq-gcard")[0].click();
    assert.deepEqual(opened, ["a"]);
  });
  it("offline tiles restore only facet captions inside a keyboard-accessible scroll region", () => {
    const raw = {
      grid: [{ left: "6.0%", top: "16.0%" }, { left: "51.0%", top: "16.0%" }],
      title: [
        { text: "Growth", subtext: "Annual change" },
        { text: "East", left: "6.0%", top: "12.5%", link: "https://example.invalid" },
        { text: "West", left: "51.0%", top: "12.5%", triggerEvent: true },
      ],
    };
    const cases = [raw, { ...raw, grid: raw.grid.slice(0, 1) }, { ...raw, geo: {} }, { baseOption: raw, options: [] }];
    const tiles = cases.map((_, i) => ({ id: String(i), title: i ? "Other" : "Growth", kind: "chart" }));
    const payload = {
      dashboard: { pages: [{ id: "p", tiles }] },
      tiles: Object.fromEntries(cases.map((option, i) => ["p:" + i, { states: { "[]": { option } } }])),
    };
    const failed = "A.Price: 1 row has an error and is left out of totals";
    payload.tiles["p:0"].states["[]"].warnings = [failed];
    const host = new El("div"), painted = [];
    const browser = {
      document: {
        ...document, documentElement: new El("html"), getElementById: () => true, addEventListener() {},
        createElement: (tag) => Object.assign(new El(tag), {
          isConnected: true, clientHeight: 360,
          prepend(el) { this.children.unshift(el); },
          replaceWith(el) { Object.assign(this, el); },
        }),
      },
      location: { hash: "" }, history: { replaceState() {} }, localStorage: { getItem: () => null },
      addEventListener() {}, requestAnimationFrame: (fn) => fn(),
      echarts: { init: () => ({ setOption: (o) => painted.push(o), on() {}, dispose() {} }) },
    };
    const originals = Object.keys(browser).map((key) => [key, Object.getOwnPropertyDescriptor(globalThis, key)]);
    try {
      for (const [key, value] of Object.entries(browser)) Object.defineProperty(globalThis, key, { configurable: true, value });
      const app = globalThis.KalqOffline.mount(payload, host);
      for (let i = 0; i < 2; i++) {
        if (i) app.refresh();
        const [facet, single, map, timeline] = painted.splice(0);
        assert.deepEqual(facet.title?.map((t) => t.text), ["East", "West"]);
        assert.ok(facet.title.every((t) => !("link" in t) && !("triggerEvent" in t)));
        assert.equal(single.title, undefined);
        assert.equal(map.title, undefined);
        assert.equal(timeline.baseOption.title, undefined);
        const regions = byClass(host, "kq-tile-facets");
        const shown = byClass(host, "kq-warn");
        assert.equal(shown.length, 1, "only the tile with failed rows says so, once");
        assert.ok(shown[0].textContent.includes(failed));
        assert.equal(regions.length, 1);
        assert.equal(regions[0].getAttribute("role"), "region");
        assert.equal(regions[0].getAttribute("tabindex"), "0");
        assert.match(regions[0].getAttribute("aria-label"), /Growth/);
        assert.equal(regions[0].getAttribute("aria-description"), "Panels: East, West");
        assert.equal(byClass(regions[0], "kq-chart").length, 1);
        assert.equal(byClass(host, "kq-tile-sub")[0].textContent, "Annual change");
        assert.equal(host.findAll((el) => el.tagName === "H2" && el.textContent === "Growth").length, 1);
      }
      assert.equal(raw.title.length, 3);
      tiles[0].title = "   ";
      raw.title[1].text = "North";
      globalThis.KalqOffline.mount(payload, host);
      const [refreshed] = byClass(host, "kq-tile-facets");
      assert.equal(refreshed.getAttribute("aria-label"), "Chart, scroll for all panels");
      assert.equal(refreshed.getAttribute("aria-description"), "Panels: North, West");
      assert.equal(byClass(refreshed, "kq-chart")[0].getAttribute("aria-label"), "chart");
    } finally {
      for (const [key, desc] of originals) {
        if (desc) Object.defineProperty(globalThis, key, desc);
        else delete globalThis[key];
      }
    }
  });
  it("gallery detail keeps panel captions under one heading without changing cards or timelines", async () => {
    const grid = [{ left: "6.0%", top: "16.0%" }, { left: "51.0%", top: "16.0%" }];
    const panels = grid.map(({ left }, i) => ({ text: i ? "Forecast" : "History", left, top: "12.5%" }));
    const raw = { grid, title: [{ text: "Growth", left: "left" }, ...panels], xAxis: [{ name: "year" }], yAxis: [{ name: "Growth (%)" }] };
    const custom = { ...raw, title: [{ text: "Growth", left: "6.0%", top: "0.0%" }] };
    const ties = { grid: [{ left: "6.0%", top: "30.8%" }, { left: "6.0%", top: "74.2%" }], title: [
      { text: "A", left: "6.0%", top: "27.2%" }, { text: "B", left: "6.0%", top: "70.8%" },
      { text: "Too far", left: "6.0%", top: "27.1%" }, { text: "Wrong column", left: "7.0%", top: "27.2%" },
    ] };
    const item = { name: "growth", title: "Growth" };
    const original = { document, addEventListener: globalThis.addEventListener, echarts: globalThis.echarts };
    const painted = [];
    try {
      globalThis.document = { ...original.document, querySelector: () => new El("main"), createElement: (tag) => Object.assign(new El(tag), { showModal() { this.open = true; } }) };
      globalThis.addEventListener = () => {};
      globalThis.echarts = { init: () => ({ setOption: (o) => painted.push(o), resize() {}, clear() {} }) };
      const cases = [raw, { ...raw, title: panels }, { ...raw, grid: grid.slice(0, 1) }, { baseOption: raw, options: [] }, custom, ties];
      const list = cases.map((_, i) => ({ ...item, name: String(i) }));
      const dlg = ui.chartDetail({ item: list[0], list, load: async (name) => cases[+name], prepare: (o) => core.stripTitles(o).option, store: { get: () => [] } });
      const box = byClass(dlg, "kq-detail-box")[0];
      for (const i of cases.keys()) {
        if (i) dlg.findAll((el) => el.getAttribute("data-act") === "next")[0].click();
        assert.equal(box.getAttribute("aria-description"), null);
        await Promise.resolve();
        assert.deepEqual(dlg.findAll((el) => el.tagName === "H2").map((el) => el.textContent), ["Growth"]);
        const faceted = i < 2 || cases[i] === ties;
        assert.equal(box.classList.contains("kq-detail-facets"), faceted);
        assert.equal(box.getAttribute("role"), faceted ? "region" : null);
        assert.equal(box.getAttribute("aria-label"), faceted ? "Growth chart, scroll horizontally" : null);
        assert.equal(box.getAttribute("aria-description"), i < 2 ? "Panels: History, Forecast" : cases[i] === ties ? "Panels: A, B" : null);
        assert.equal(box.scrollLeft, 0);
        box.scrollLeft = 120;
      }
      dlg.findAll((el) => el.getAttribute("data-act") === "prev")[0].click();
      assert.equal(box.getAttribute("aria-description"), null);
      await Promise.resolve();
      assert.equal(box.getAttribute("aria-description"), null);
    } finally {
      Object.assign(globalThis, original);
    }
    for (const o of painted.slice(0, 2)) {
      assert.deepEqual(o.title?.map(({ text, left, top }) => ({ text, left, top })), panels);
      assert.equal(o.xAxis[0].name, "");
      assert.equal(o.yAxis[0].name, "Growth (%)");
    }
    assert.equal(painted[2].title, undefined);
    assert.equal(painted[3].baseOption.title, undefined);
    assert.equal(painted[4].title, undefined);
    assert.deepEqual(painted[5].title.map((t) => t.text), ["A", "B"]);
    assert.equal(core.stripTitles(raw).option.title, undefined);
    assert.equal(raw.xAxis[0].name, "year");
  });
  it("gallery detail ignores stale loads, including revisits, failures and closed dialogs", async () => {
    const original = { document, addEventListener: globalThis.addEventListener, echarts: globalThis.echarts };
    const loads = [], painted = [];
    const load = () => new Promise((resolve, reject) => loads.push({ resolve, reject }));
    const list = [{ name: "a" }, { name: "b" }];
    try {
      globalThis.document = { ...original.document, querySelector: () => new El("main"), createElement: (tag) => Object.assign(new El(tag), { showModal() { this.open = true; } }) };
      globalThis.addEventListener = () => {};
      globalThis.echarts = { init: () => ({ setOption: (o) => painted.push(o.title), resize() {}, clear() {} }) };
      const dlg = ui.chartDetail({ item: list[0], list, load, store: { get: () => [] } });
      const click = (act) => dlg.findAll((el) => el.getAttribute("data-act") === act)[0].click();
      const status = byClass(dlg, "kq-detail-status")[0];
      click("next");
      click("prev");
      loads[2].resolve({ title: "new a" });
      await Promise.resolve();
      loads[0].resolve({ title: "old a" });
      loads[1].reject(new Error("old b"));
      await Promise.resolve();
      assert.equal(status.textContent, "");
      assert.deepEqual(painted, ["new a"]);

      click("next");
      loads[3].reject(new Error("current b"));
      await Promise.resolve();
      assert.match(status.textContent, /current b/);
      click("prev");
      loads[4].resolve({ title: "recovered" });
      await Promise.resolve();
      assert.equal(status.textContent, "");
      assert.deepEqual(painted, ["new a", "recovered"]);

      click("next");
      click("prev");
      click("next");
      loads[5].reject(new Error("old b again"));
      await Promise.resolve();
      assert.equal(status.textContent, "Loading…");
      dlg.open = false;
      loads[6].reject(new Error("closed"));
      loads[7].resolve({ title: "closed" });
      await Promise.resolve();
      assert.equal(status.textContent, "Loading…");
      assert.deepEqual(painted, ["new a", "recovered"]);
    } finally {
      Object.assign(globalThis, original);
    }
  });
  it("param controls: segmented for <=3 options, chips for multi, play cluster", () => {
    const changes = [];
    const seg = ui.paramControl(DEFS.find((d) => d.id === "mode"), 1, (v) => changes.push(v), {});
    const btns = byClass(seg, "kq-seg-btn");
    assert.deepEqual(btns.map((b) => [b.textContent, b.getAttribute("aria-checked")]), [["Absolute", "false"], ["Change", "true"]]);
    btns[0].click();
    assert.deepEqual(changes, [0]);
    const multi = ui.paramControl(DEFS.find((d) => d.id === "countries"), ["United States", "China"], (v) => changes.push(v), {});
    assert.equal(byClass(multi, "kq-chip").length, 2);
    byClass(multi, "kq-chip-x")[0].click();
    assert.deepEqual(changes.at(-1), ["China"]);
    const play = ui.paramControl(DEFS.find((d) => d.id === "year"), 2024, () => {}, { player: ui.createPlayer() });
    assert.equal(byClass(play, "kq-play-btn").length, 1);
    assert.equal(byClass(play, "kq-play-val")[0].textContent, "2024");
  });
});

// short tiles get fewer value-axis ticks so the y labels never overlap.
describe("fitAxes", () => {
  const opt = () => ({ grid: { top: 40, bottom: 40 }, xAxis: { type: "category" }, yAxis: { type: "value", name: "Amount" } });
  it("fewer ticks in a short tile, more in a tall one, capped at 5", () => {
    assert.equal(core.fitAxes(opt(), 180).yAxis.splitNumber, 1);
    assert.equal(core.fitAxes(opt(), 240).yAxis.splitNumber, 3);
    assert.equal(core.fitAxes(opt(), 600).yAxis.splitNumber, 5);
    assert.equal(core.fitAxes(opt(), 180).yAxis.axisLabel.hideOverlap, true);
    assert.equal(core.fitAxes(opt(), 180).yAxis.name, "Amount");
  });
  it("leaves category axes, explicit ticks, unknown heights and timeline base options right", () => {
    const horiz = { yAxis: [{ type: "category" }, { type: "value", interval: 10 }] };
    assert.deepEqual(core.fitAxes(horiz, 180), horiz);
    const o = opt();
    assert.equal(core.fitAxes(o, 0), o);
    const tl = core.fitAxes({ baseOption: opt(), options: [] }, 180);
    assert.equal(tl.baseOption.yAxis.splitNumber, 1);
  });
  // a reused timeline option must not be locked to the first height it was drawn at.
  it("never changes the caller's option, timeline base options included", () => {
    const input = { baseOption: opt(), options: [] };
    const snapshot = JSON.parse(JSON.stringify(input));
    const short = core.fitAxes(input, 180);
    assert.deepEqual(input, snapshot, "input untouched");
    assert.notEqual(short, input);
    assert.equal(core.fitAxes(input, 600).baseOption.yAxis.splitNumber, 5, "a taller repaint gets more ticks");
    const plain = opt();
    const plainSnap = JSON.parse(JSON.stringify(plain));
    core.fitAxes(plain, 180);
    assert.deepEqual(plain, plainSnap);
  });
  it("treats an untyped axis with a data list as a category axis", () => {
    const o = { yAxis: { data: ["a", "b", "c"] } };
    assert.deepEqual(core.fitAxes(o, 180), o);
    assert.equal(core.fitAxes({ yAxis: {} }, 180).yAxis.splitNumber, 1, "untyped without data is a value axis");
  });
});

describe("failed calculated rows", () => {
  it("become visible text, and nothing is added when there are none", () => {
    assert.equal(ui.warningList(undefined), null);
    assert.equal(ui.warningList([]), null);
    const el = ui.warningList(["A.Price: 1 row has an error and is left out of totals"]);
    assert.match(el.textContent ?? "", /A\.Price: 1 row has an error/);
  });
});
