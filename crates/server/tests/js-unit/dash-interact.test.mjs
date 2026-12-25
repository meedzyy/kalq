import { describe, it } from "node:test";
import assert from "node:assert/strict";

import { dimOption, highlightByField, highlightOption, interactionMode, isSource, isTarget, modesFor, rowMatcher, setInteraction } from "../../web/js/dash-interact.js";

const op = (d) => d?.itemStyle?.opacity;

describe("interaction mode resolution", () => {
  it("defaults to filter when nothing is configured", () => {
    assert.equal(interactionMode({ id: "a" }, "src"), "filter");
    assert.equal(interactionMode({ id: "a", interactions: {} }, "src"), "filter");
  });
  it("uses the tile default, and a per-source key overrides it", () => {
    const t = { interactions: { "*": "highlight", chart1: "none" } };
    assert.equal(interactionMode(t, "chart1"), "none");
    assert.equal(interactionMode(t, "chart2"), "highlight");
    assert.equal(interactionMode(t, null), "highlight");
  });
  it("ignores invalid values like the server does (falls back to filter)", () => {
    assert.equal(interactionMode({ interactions: { "*": "bogus" } }, "x"), "filter");
  });
  it("setInteraction keeps the map minimal and reports changes", () => {
    const t = { id: "k" };
    assert.equal(setInteraction(t, "chart1", "filter"), false);
    assert.equal(t.interactions, undefined);
    assert.equal(setInteraction(t, "chart1", "none"), true);
    assert.deepEqual(t.interactions, { chart1: "none" });
    assert.equal(setInteraction(t, "*", "highlight"), true);
    assert.deepEqual(t.interactions, { chart1: "none", "*": "highlight" });
    // per-source equal to the tile default is dropped
    assert.equal(setInteraction(t, "chart1", "highlight"), true);
    assert.deepEqual(t.interactions, { "*": "highlight" });
    assert.equal(setInteraction(t, "*", "filter"), true);
    assert.equal(t.interactions, undefined);
    assert.throws(() => setInteraction(t, "*", "dim"), /filter, highlight or none/);
  });
  it("knows sources, targets and the modes each target offers", () => {
    assert.ok(isSource({ kind: "chart" }) && isSource({ kind: "map" }) && !isSource({ kind: "kpi" }));
    assert.ok(isTarget({ kind: "table" }) && !isTarget({ kind: "text" }) && !isTarget({ kind: "slicer" }));
    assert.deepEqual(modesFor({ kind: "kpi" }), ["filter", "none"]);
    assert.deepEqual(modesFor({ kind: "chart" }), ["filter", "highlight", "none"]);
  });
});

describe("highlight by field", () => {
  const bar = {
    xAxis: { type: "category", data: ["North", "South", "East"] },
    yAxis: { type: "value" },
    series: [
      { type: "bar", name: "YES", data: [1, 2, 3] },
      { type: "bar", name: "NO", data: [4, 5, 6] },
    ],
  };
  const fields = { x: "Region", y: "Money Amount", color: "Category 1" };

  it("dims x categories that are not selected (case-insensitive field match)", () => {
    const out = highlightByField(bar, [{ field: "region", values: ["East"] }], fields);
    assert.equal(op(out.series[0].data[0]), 0.22);
    assert.equal(op(out.series[0].data[1]), 0.22);
    assert.equal(op(out.series[0].data[2]), undefined);
    assert.equal(out.series[0].data[2].value, 3);
    assert.equal(bar.series[0].data[0], 1, "input is not mutated");
  });
  it("dims whole series when the field is the colour channel", () => {
    const out = highlightByField(bar, [{ field: "Category 1", values: ["NO"] }], fields);
    assert.equal(out.series[0].itemStyle.opacity, 0.22);
    assert.ok(out.series[0].data.every((d) => op(d) === 0.22));
    assert.equal(out.series[1].itemStyle, undefined);
  });
  it("combines several highlights (AND) and ignores fields the chart does not show", () => {
    const out = highlightByField(bar, [{ field: "Region", values: ["North", "East"] }, { field: "Units", values: ["10"] }], fields);
    assert.equal(op(out.series[1].data[0]), undefined);
    assert.equal(op(out.series[1].data[1]), 0.22);
    assert.equal(highlightByField(bar, [{ field: "Units", values: ["10"] }], fields).series[0].data[0], 1);
    assert.equal(highlightByField(bar, [], fields), bar);
  });
  it("matches pie slices by colour field and maps by geo field", () => {
    const pie = { series: [{ type: "pie", data: [{ name: "YES", value: 3 }, { name: "NO", value: 2 }] }] };
    const p = highlightByField(pie, [{ field: "Category 1", values: ["YES"] }], { color: "Category 1" });
    assert.equal(op(p.series[0].data[0]), undefined);
    assert.equal(op(p.series[0].data[1]), 0.22);
    const map = { series: [{ type: "map", data: [{ name: "France", value: 1 }, { name: "Spain", value: 2 }] }] };
    const m = highlightByField(map, [{ field: "country", values: ["Spain"] }], { geo: "Country" });
    assert.deepEqual(m.series[0].data.map((d) => d.selected), [false, true]);
  });
  it("leaves timeline (baseOption) charts alone", () => {
    const tl = { baseOption: { timeline: { data: [1] } }, options: [] };
    assert.equal(highlightByField(tl, [{ field: "Region", values: ["x"] }], fields), tl);
  });
  it("highlightOption still dims by the clicked values on the source tile", () => {
    const out = highlightOption(bar, ["South"]);
    assert.equal(op(out.series[0].data[1]), undefined);
    assert.equal(op(out.series[0].data[0]), 0.22);
    assert.equal(dimOption(bar, null, null), bar);
  });
  it("rowMatcher picks table rows on shown columns only", () => {
    const keep = rowMatcher(["Region", "v"], [{ field: "region", values: ["East"] }]);
    assert.equal(keep(["East", 1]), true);
    assert.equal(keep(["West", 1]), false);
    assert.equal(rowMatcher(["v"], [{ field: "Region", values: ["East"] }]), null);
  });
});
