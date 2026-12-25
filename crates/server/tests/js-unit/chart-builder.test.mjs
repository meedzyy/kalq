import { describe, it } from "node:test";
import assert from "node:assert/strict";

import { bestWell, compat, fieldInfos, inferKind, sectionOf, suggestVisuals } from "../../web/js/chart-kinds.js";
import { MARKS, MARKS_3D, MARK_GROUPS, channelsFor, wellsFor } from "../../web/js/chart-marks.js";
import { initialChartState, reduceChartState, SINGLE_CHANNELS } from "../../web/js/chart-state.js";
import { compileSizeExpr, needsGl } from "../../web/js/gl.js";
import { fillTemplate, previewSql, visualIconSrc } from "../../web/js/visual-template.js";

const F = (name, kind) => ({ name, type: "", kind, role: kind === "number" ? "measure" : "dimension" });

describe("field kinds", () => {
  it("infers kinds from type and name", () => {
    assert.equal(inferKind({ name: "revenue", type: "DOUBLE" }), "number");
    assert.equal(inferKind({ name: "order_date", type: "DATE" }), "time");
    assert.equal(inferKind({ name: "ts", type: "TIMESTAMP WITH TIME ZONE" }), "time");
    assert.equal(inferKind({ name: "year", type: "BIGINT" }), "time");
    assert.equal(inferKind({ name: "latitude", type: "DOUBLE" }), "latitude");
    assert.equal(inferKind({ name: "lng", type: "DOUBLE" }), "longitude");
    assert.equal(inferKind({ name: "Country", type: "VARCHAR" }), "country");
    assert.equal(inferKind({ name: "iso3", type: "VARCHAR" }), "country");
    assert.equal(inferKind({ name: "region", type: "VARCHAR" }), "category");
    assert.equal(inferKind({ name: "active", type: "BOOLEAN" }), "boolean");
    // a text column named "geo" is not assumed to be a country
    assert.equal(inferKind({ name: "geo", type: "VARCHAR" }), "category");
  });

  it("server kinds win over inference, unknown kinds fall back", () => {
    const cols = [{ name: "a", type: "VARCHAR" }, { name: "b", type: "DOUBLE" }];
    const out = fieldInfos(cols, [{ name: "a", kind: "country", role: "dimension" }, { name: "b", kind: "weird" }]);
    assert.equal(out[0].kind, "country");
    assert.equal(out[1].kind, "number");
    assert.equal(out[1].role, "measure");
    assert.deepEqual(fieldInfos(cols, null).map((f) => f.kind), ["category", "number"]);
    const lon = fieldInfos([{ name: "longitude", type: "DOUBLE" }], [{ name: "longitude", kind: "number", role: "measure" }])[0];
    assert.equal(lon.kind, "longitude");
    assert.equal(lon.role, "dimension");
  });

  it("groups fields into Measures / Dimensions / Time / Location", () => {
    assert.equal(sectionOf("number", "measure"), "measures");
    assert.equal(sectionOf("category", "dimension"), "dimensions");
    assert.equal(sectionOf("time", "dimension"), "time");
    for (const k of ["country", "latitude", "longitude"]) assert.equal(sectionOf(k, "dimension"), "location");
  });

  it("well compatibility", () => {
    assert.equal(compat("number", "number"), "ok");
    assert.equal(compat("category", "number"), "no");
    assert.equal(compat("latitude", "number"), "ok");
    assert.equal(compat("number", "category"), "no");
    assert.equal(compat("country", "country"), "ok");
    assert.equal(compat("category", "country"), "ok");
    assert.equal(compat("number", "country"), "no");
    assert.equal(compat("time", "time"), "ok");
    assert.equal(compat("category", "time"), "no");
    assert.equal(compat("text", "any"), "ok");
  });

  it("double-click picks the best well, never an optional one first", () => {
    const bar = wellsFor("bar").wells;
    const empty = () => false;
    assert.equal(bestWell("category", bar, empty), "x");
    assert.equal(bestWell("number", bar, empty), "y");
    assert.equal(bestWell("number", bar, (id) => id === "y"), "x");
    assert.equal(bestWell("time", bar, empty), "x");
    const withExtra = [...bar, { id: "shape", kind: "category", extra: true }];
    assert.equal(bestWell("category", withExtra, (id) => id === "x"), "color");
    assert.equal(bestWell("country", wellsFor("choropleth").wells, empty), "geo");
    assert.equal(bestWell("number", wellsFor("choropleth").wells, empty), "color");
    const pts = wellsFor("geo_scatter").wells;
    assert.equal(bestWell("latitude", pts, empty), "latitude");
    assert.equal(bestWell("longitude", pts, empty), "longitude");
    assert.equal(bestWell("category", wellsFor("scatter3d").wells, empty), "color");
  });
});

describe("suggested visuals", () => {
  const marks = (picked) => suggestVisuals(picked, picked).map((s) => s.mark);
  it("time + number -> line", () => assert.equal(marks([F("date", "time"), F("sales", "number")])[0], "line"));
  it("country + number -> choropleth", () => {
    const s = suggestVisuals([F("country", "country"), F("gdp", "number")]);
    assert.equal(s[0].mark, "choropleth");
    assert.deepEqual(s[0].enc, { geo: "country", color: "gdp" });
  });
  it("lat + lon -> map points and globe", () => {
    const m = marks([F("lat", "latitude"), F("lon", "longitude")]);
    assert.deepEqual(m.slice(0, 2), ["geo_scatter", "globe"]);
  });
  it("lat alone completes lon from the source", () => {
    const s = suggestVisuals([F("lat", "latitude")], [F("lat", "latitude"), F("lon", "longitude")]);
    assert.equal(s[0].mark, "geo_scatter");
    assert.equal(s[0].enc.longitude, "lon");
  });
  it("3 numbers -> 3D scatter", () => assert.ok(marks([F("a", "number"), F("b", "number"), F("c", "number")]).includes("scatter3d")));
  it("category + number -> bar", () => assert.equal(marks([F("region", "category"), F("sales", "number")])[0], "bar"));
  it("2 categories + number -> heatmap", () =>
    assert.equal(marks([F("a", "category"), F("b", "category"), F("v", "number")])[0], "heatmap"));
  it("at most 4, all known marks, no duplicates", () => {
    const s = suggestVisuals([F("d", "time"), F("c", "country"), F("a", "category"), F("b", "category"), F("x", "number"), F("y", "number"), F("z", "number")]);
    assert.ok(s.length <= 4);
    assert.equal(new Set(s.map((x) => x.mark)).size, s.length);
    for (const x of s) assert.ok(MARKS[x.mark], x.mark);
  });
  it("nothing picked -> nothing suggested", () => assert.deepEqual(suggestVisuals([], [F("a", "number")]), []));
});

describe("mark catalog", () => {
  it("has the map and 3D types with the contract's channel ids", () => {
    assert.deepEqual(wellsFor("choropleth").wells.slice(0, 2).map((w) => w.id), ["geo", "color"]);
    assert.deepEqual(wellsFor("geo_scatter").wells.map((w) => w.id), ["latitude", "longitude", "size", "color", "tooltip"]);
    assert.deepEqual(wellsFor("globe").wells.map((w) => w.id), ["latitude", "longitude", "size", "color"]);
    assert.deepEqual(wellsFor("surface3d").wells.map((w) => w.id), ["x", "y", "z"]);
    assert.deepEqual(wellsFor("line3d").wells.map((w) => w.id), ["x", "y", "z", "color", "time"]);
    for (const m of ["surface3d", "line3d", "globe"]) assert.ok(MARKS_3D.has(m));
    for (const ch of ["geo", "latitude", "longitude", "x", "y", "z", "color", "size", "time"]) assert.ok(SINGLE_CHANNELS.includes(ch), ch);
  });
  it("every gallery mark has wells and every well channel is a real channel", () => {
    const real = new Set([...SINGLE_CHANNELS, "tooltip"]);
    for (const g of MARK_GROUPS) {
      for (const [id] of g.marks) {
        for (const ch of channelsFor(id)) assert.ok(real.has(ch), `${id}: ${ch}`);
      }
    }
    const groups = MARK_GROUPS.map((g) => g.label);
    for (const want of ["Compare & trend", "Relate & distribute", "Part of whole", "Time", "Location & maps", "3D & many dimensions", "Custom"]) {
      assert.ok(groups.includes(want), want);
    }
  });
});

describe("chart state: maps, 3D and custom visuals round-trip", () => {
  it("map encodings load from a saved spec", () => {
    const s = reduceChartState(initialChartState(), {
      type: "LOAD_SAVED",
      spec: { mark: "choropleth", encodings: { geo: { field: "country" }, color: { field: "gdp", aggregate: "sum" } } },
    });
    assert.equal(s.mark, "choropleth");
    assert.equal(s.enc.geo.field, "country");
    assert.equal(s.enc.color.aggregate, "sum");
    const p = reduceChartState(initialChartState(), {
      type: "LOAD_SAVED",
      spec: { mark: "geo_scatter", encodings: { latitude: { field: "lat" }, longitude: { field: "lon" } } },
    });
    assert.equal(p.enc.latitude.field, "lat");
    assert.equal(p.enc.longitude.field, "lon");
    assert.equal(p.yAgg, "none");
  });

  it("SET_VISUAL / SET_SLOT / LOAD_SAVED keep slots, SET_MARK leaves the visual", () => {
    let s = initialChartState({ source: { kind: "table", name: "t" } });
    s = reduceChartState(s, { type: "SET_VISUAL", visual: "waterfall", slots: { step: { field: "stage" } } });
    assert.equal(s.mark, "custom");
    assert.equal(s.visual, "waterfall");
    s = reduceChartState(s, { type: "SET_SLOT", slot: "value", field: "amount", aggregate: "sum" });
    assert.deepEqual(s.slots, { step: { field: "stage" }, value: { field: "amount", aggregate: "sum" } });
    s = reduceChartState(s, { type: "SET_SLOT", slot: "value", field: "amount", aggregate: "" });
    assert.deepEqual(s.slots.value, { field: "amount" });
    s = reduceChartState(s, { type: "SET_SLOT", slot: "step", remove: true });
    assert.deepEqual(Object.keys(s.slots), ["value"]);

    const saved = { mark: "custom", visual: "waterfall", encodings: { slots: { step: { field: "stage" }, value: { field: "amount", aggregate: "sum" } } } };
    const loaded = reduceChartState(initialChartState(), { type: "LOAD_SAVED", spec: saved, name: "w" });
    assert.equal(loaded.visual, "waterfall");
    assert.deepEqual(loaded.slots, saved.encodings.slots);

    const cleared = reduceChartState(loaded, { type: "CLEAR" });
    assert.equal(cleared.visual, "waterfall");
    assert.deepEqual(cleared.slots, {});

    const bar = reduceChartState(loaded, { type: "SET_MARK", mark: "bar" });
    assert.equal(bar.visual, null);
    assert.deepEqual(bar.slots, {});
    // a plain custom ECharts chart has no visual
    const raw = reduceChartState(initialChartState(), { type: "LOAD_SAVED", spec: { mark: "custom", raw_option: { series: [] } } });
    assert.equal(raw.visual, null);
  });

  it("SET_SOURCE keeps the chosen visual type but drops its fields", () => {
    let s = reduceChartState(initialChartState(), { type: "SET_VISUAL", visual: "slope", slots: { a: { field: "x" } } });
    s = reduceChartState(s, { type: "SET_SOURCE", source: { kind: "table", name: "other" } });
    assert.equal(s.visual, "slope");
    assert.deepEqual(s.slots, {});
  });
});

describe("echarts-gl without eval", () => {
  it("compiles the size expressions echarts-gl uses", () => {
    assert.equal(compileSizeExpr("width * 1.0 / 2")(800, 600, 2), 400);
    assert.equal(compileSizeExpr("height * 1.0")(800, 600, 2), 600);
    assert.deepEqual(compileSizeExpr(" [width * 1.0 / 16, height / 16] ")(1600, 320, 1), [100, 20]);
    assert.equal(compileSizeExpr("(width + height) * dpr - 1")(1, 2, 3), 8);
  });
  it("rejects anything that is not arithmetic", () => {
    for (const bad of ["alert(1)", "width; fetch('x')", "this", "width.constructor", "[width,", ""]) {
      assert.throws(() => compileSizeExpr(bad), /Invalid expression/, bad);
    }
  });
  it("detects options that need echarts-gl", () => {
    assert.ok(needsGl({ grid3D: {}, series: [{ type: "scatter3D" }] }));
    assert.ok(needsGl({ globe: {} }));
    assert.ok(needsGl({ baseOption: { series: [{ type: "surface" }], xAxis3D: {} } }));
    assert.ok(!needsGl({ series: [{ type: "map" }] }));
    assert.ok(!needsGl({ xAxis: {}, series: [{ type: "bar" }] }));
  });
});

describe("custom visual templates", () => {
  it("fills {{slot.id}} with JSON-safe field titles", () => {
    const t = '{"xAxis":{"name":"{{slot.cat}}"},"yAxis":{"name":"{{ slot.v }}"}}';
    const o = JSON.parse(fillTemplate(t, { cat: 'Region "A"', v: "Sales\\n" }));
    assert.equal(o.xAxis.name, 'Region "A"');
    assert.equal(o.yAxis.name, "Sales\\n");
  });
  it("fills {{theme.key}} per theme and leaves unknown keys", () => {
    assert.equal(fillTemplate('"{{theme.muted}}"', {}), '"#64748b"');
    assert.equal(fillTemplate('"{{theme.muted}}"', {}, true), '"#94a3b8"');
    assert.equal(fillTemplate('"{{theme.nope}}"', {}), '"{{theme.nope}}"');
  });
  it("builds a grouped preview query aliased to slot ids", () => {
    const sql = previewSql({ kind: "table", name: "sales" }, [{ id: "cat" }, { id: "v", aggregate: "sum" }], { cat: "region", v: "amount" });
    assert.equal(sql, 'SELECT "region" AS "cat", SUM("amount") AS "v" FROM "sales" GROUP BY "region" ORDER BY 1 LIMIT 400');
    const raw = previewSql({ kind: "sql", sql: "select 1 a" }, [{ id: "a" }], { a: 'we"ird' }, 10);
    assert.equal(raw, 'SELECT "we""ird" AS "a" FROM (select 1 a) AS _src LIMIT 10');
    assert.equal(previewSql({ kind: "table", name: "t" }, [{ id: "a" }], {}), null);
  });
  it("only accepts SVG icons, always as a data URI for <img>", () => {
    assert.match(visualIconSrc('<svg viewBox="0 0 1 1"></svg>'), /^data:image\/svg\+xml,%3Csvg/);
    assert.equal(visualIconSrc("data:image/svg+xml,%3Csvg%3E"), "data:image/svg+xml,%3Csvg%3E");
    assert.equal(visualIconSrc("javascript:alert(1)"), null);
    assert.equal(visualIconSrc("data:text/html,<script>"), null);
    assert.equal(visualIconSrc("<img src=x onerror=alert(1)>"), null);
    assert.equal(visualIconSrc(null), null);
  });
});
