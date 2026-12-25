import { it } from "node:test";
import assert from "node:assert/strict";

it("Studio tile keeps generated panel names and a separate subtitle without replaying title attributes", async () => {
  globalThis.window = { location: { search: "" }, echarts: {} };
  globalThis.document = { querySelector: () => null };
  const { TileView } = await import("../../web/js/dash-tiles.js");
  const option = {
    title: [
      { text: "Growth", subtext: "Annual change" },
      { text: "East", top: "8.5%", left: "5%", link: "https://example.invalid" },
      { text: "West", top: "8.6%", left: "55%", triggerEvent: true },
    ],
    grid: [{ top: "12%", left: "5%" }, { top: "12%", left: "55%" }],
    series: [],
  };
  const dom = { clientHeight: 400 };
  let painted;
  const view = {
    res: { option }, host: { editing: () => false }, subEl: {},
    inst: { getDom: () => dom, setOption: (o) => { painted = o; } },
    _stopAnim() {}, _mapChrome() {}, _setupAnim() {}, fields: () => [],
  };
  TileView.prototype._paintChart.call(view);
  assert.equal(view.subEl.textContent, "Annual change");
  assert.deepEqual(painted.title?.map((t) => t.text), ["East", "West"]);
  assert.ok(painted.title.every((t) => !("link" in t) && !("triggerEvent" in t)));
  assert.equal(option.title.length, 3);

  class Element {
    nodeType = 1;
    clientHeight = 400;
    attrs = {};
    classList = { contains: (name) => this.className === name, toggle() {} };
    setAttribute(key, value) { this.attrs[key] = value; }
    append(child) { this.child = child; child.parentElement = this; }
  }
  document.createElement = () => new Element();
  window.echarts.init = (el) => ({ getDom: () => el, setOption() {} });
  Object.assign(view, {
    body: new Element(), el: new Element(), tile: { kind: "chart" }, titleEl: { textContent: "Growth" },
    _disposeChart() {}, _bindChart() {},
  });
  TileView.prototype._paintChart.call(view, true);
  const region = view.body.child;
  assert.equal(region.attrs["aria-description"], "Panels: East, West");
  assert.equal(region.child.attrs["aria-description"], undefined);
  for (const [title, label] of [["Renamed", "Renamed chart"], ["   ", "Chart"], ["", "Chart"]]) {
    view.tile.title = title;
    TileView.prototype.updateTitle.call(view);
    assert.equal(region.attrs["aria-label"], label + ", scroll horizontally");
    assert.equal(region.child.attrs["aria-label"].toLowerCase(), title.trim().toLowerCase() || "chart");
  }
  option.title[1].text = "<North & South>";
  TileView.prototype._paintChart.call(view);
  assert.equal(region.attrs["aria-description"], "Panels: <North & South>, West");
});
