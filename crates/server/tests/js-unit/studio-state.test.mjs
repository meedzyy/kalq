import { describe, it } from "node:test";
import assert from "node:assert/strict";

import {
  chartHintText,
  defaultAggForMark,
  formatSamplingBadge,
  initialChartState,
  reduceChartState,
} from "../../web/js/chart-state.js";

import {
  columnNumberFormat,
  formatCompact,
  formatWithRule,
  isYearLikeColumn,
  stripInferredUnits,
} from "../../web/js/format.js";

import { hideTimeline, polishOption } from "../../web/js/chart-fix.js";

describe("chart-state reducer", () => {
  it("initializes cleanly with bar defaults", () => {
    const s = initialChartState();
    assert.equal(s.mark, "bar");
    assert.equal(s.yAgg, "sum");
    assert.equal(s.title, "");
    assert.equal(s.saveName, "");
    assert.equal(s.enc.x, null);
    assert.equal(s.enc.y, null);
    assert.deepEqual(s.annotations, []);
    assert.equal(s.max_marks, null);
    assert.equal(s.showBarRaceTimePrompt, false);
  });

  it("SET_SOURCE always clears title, autoTitle, saveName, channels, story text, annotations, and invalidates suggestions", () => {
    let s = initialChartState({
      source: { kind: "table", name: "sales" },
      mark: "bar",
      title: "Revenue by Region",
      autoTitle: "Revenue by Region",
      saveName: "revenue_by_region",
      subtitle: "FY2026 summary",
      source_note: "Internal ledger",
      annotations: [{ kind: "yline", y: 100, label: "Target" }],
      max_marks: 10000,
    });
    s = reduceChartState(s, { type: "SET_CHANNEL", channel: "x", field: "region" });
    s = reduceChartState(s, { type: "SET_CHANNEL", channel: "y", field: "revenue" });
    s = reduceChartState(s, { type: "SET_CHANNEL", channel: "tooltip", field: "order_id" });
    const prevVersion = s.suggestionsVersion;

    const next = reduceChartState(s, { type: "SET_SOURCE", source: { kind: "table", name: "quakes" } });

    assert.equal(next.source.name, "quakes");
    assert.equal(next.title, "");
    assert.equal(next.autoTitle, null);
    assert.equal(next.saveName, "");
    assert.equal(next.subtitle, "");
    assert.equal(next.source_note, "");
    assert.deepEqual(next.annotations, []);
    assert.equal(next.enc.x, null);
    assert.equal(next.enc.y, null);
    assert.deepEqual(next.tooltip, []);
    assert.equal(next.max_marks, null);
    assert.equal(next.suggestionsVersion, prevVersion + 1);
    // Purity: previous state must remain untouched
    assert.equal(s.title, "Revenue by Region");
    assert.equal(s.enc.x?.field, "region");
  });

  it("SET_SOURCE also clears user-typed title and saveName", () => {
    let s = initialChartState({ source: { kind: "table", name: "sales" } });
    s = reduceChartState(s, { type: "SET_TITLE", title: "My custom sales title" });
    s = reduceChartState(s, { type: "SET_SAVE_NAME", saveName: "my_sales_chart" });

    const next = reduceChartState(s, { type: "SET_SOURCE", source: "quakes" });
    assert.equal(next.title, "");
    assert.equal(next.saveName, "");
  });

  it("CLEAR resets yAgg to mark default and clears story text and annotations", () => {
    // Ridgeline should reset to 'none', never keeping 'mean' or 'sum'
    let ridge = initialChartState({
      source: { kind: "table", name: "quakes" },
      mark: "ridgeline",
      subtitle: "Depth distribution",
      source_note: "USGS",
      annotations: [{ kind: "xline", x: 5, label: "M5+" }],
    });
    ridge = reduceChartState(ridge, { type: "SET_CHANNEL", channel: "x", field: "mag" });
    ridge = reduceChartState(ridge, { type: "SET_CHANNEL", channel: "y", field: "magType" });
    ridge = reduceChartState(ridge, { type: "SET_AGG", aggregate: "mean" });

    const clearedRidge = reduceChartState(ridge, { type: "CLEAR" });
    assert.equal(clearedRidge.mark, "ridgeline");
    assert.equal(clearedRidge.source.name, "quakes");
    assert.equal(clearedRidge.yAgg, "none");
    assert.equal(clearedRidge.subtitle, "");
    assert.equal(clearedRidge.source_note, "");
    assert.deepEqual(clearedRidge.annotations, []);
    assert.equal(clearedRidge.enc.x, null);
    assert.equal(clearedRidge.enc.y, null);

    // Bar should reset back to 'sum' even after user picked 'median'
    let bar = initialChartState({ mark: "bar" });
    bar = reduceChartState(bar, { type: "SET_AGG", aggregate: "median" });
    const clearedBar = reduceChartState(bar, { type: "CLEAR" });
    assert.equal(clearedBar.yAgg, "sum");
  });

  it("SET_MARK adjusts default aggregation for scatter, ridgeline, custom, and bar", () => {
    assert.equal(defaultAggForMark("bar"), "sum");
    assert.equal(defaultAggForMark("scatter"), "none");
    assert.equal(defaultAggForMark("ridgeline"), "none");
    assert.equal(defaultAggForMark("custom"), "none");

    let s = initialChartState({ mark: "bar" });
    s = reduceChartState(s, { type: "SET_CHANNEL", channel: "x", field: "depth" });
    s = reduceChartState(s, { type: "SET_CHANNEL", channel: "y", field: "mag" });
    assert.equal(s.yAgg, "sum");
    assert.equal(s.enc.y?.aggregate, "sum");

    const asScatter = reduceChartState(s, { type: "SET_MARK", mark: "scatter" });
    assert.equal(asScatter.yAgg, "none");
    assert.equal(asScatter.enc.y?.aggregate, "none");

    const asRidgeline = reduceChartState(s, { type: "SET_MARK", mark: "ridgeline" });
    assert.equal(asRidgeline.yAgg, "none");
    assert.equal(asRidgeline.enc.y?.aggregate, "none");

    const backToBar = reduceChartState(asScatter, { type: "SET_MARK", mark: "bar" });
    assert.equal(backToBar.yAgg, "sum");
    assert.equal(backToBar.enc.y?.aggregate, "sum");
  });

  it("SET_CHANNEL hides bar-race Time prompt once time field is assigned", () => {
    let s = initialChartState({ mark: "bar" });
    s = reduceChartState(s, { type: "SET_MARK", mark: "bar_race" });
    assert.equal(s.showBarRaceTimePrompt, true);
    assert.match(chartHintText(s), /Pick a Time field/i);

    const withTime = reduceChartState(s, { type: "SET_CHANNEL", channel: "time", field: "year" });
    assert.equal(withTime.showBarRaceTimePrompt, false);
    assert.doesNotMatch(chartHintText(withTime), /Pick a Time field/i);

    const withoutTime = reduceChartState(withTime, { type: "SET_CHANNEL", channel: "time", field: null });
    assert.equal(withoutTime.showBarRaceTimePrompt, true);
  });

  it("SET_MAX_MARKS and LOAD_SAVED preserve explicit sampling caps and format sampling badge", () => {
    let s = initialChartState({ mark: "scatter" });
    s = reduceChartState(s, { type: "SET_MAX_MARKS", maxMarks: 0 });
    assert.equal(s.max_marks, 0);

    s = reduceChartState(s, { type: "SET_MAX_MARKS", maxMarks: 10000 });
    assert.equal(s.max_marks, 10000);

    const loaded = reduceChartState(s, {
      type: "LOAD_SAVED",
      name: "quakes_scatter",
      spec: {
        mark: "scatter",
        title: "Quakes",
        max_marks: 5000,
        encodings: { x: { field: "depth" }, y: { field: "mag" } },
      },
    });
    assert.equal(loaded.saveName, "quakes_scatter");
    assert.equal(loaded.max_marks, 5000);
    assert.equal(loaded.yAgg, "none");

    assert.equal(
      formatSamplingBadge({ sampled: true, rows_plotted: 5000, rows_source: 6087 }),
      "Showing 5,000 sampled of 6,087 rows"
    );
    assert.equal(
      formatSamplingBadge({ sampled: false, aggregated: false, rows_plotted: 5000, rows_source: 6087 }),
      "Showing 5,000 sampled of 6,087 rows"
    );
    assert.equal(formatSamplingBadge({ sampled: false, aggregated: true, rows_plotted: 12, rows_source: 6087 }), null);
    assert.equal(formatSamplingBadge({ sampled: false, aggregated: false, rows_plotted: 6087, rows_source: 6087 }), null);
  });
});

describe("format.js number craft and zero inferred currency", () => {
  it("formats magnitudes in compact notation with thin space and true minus sign", () => {
    assert.equal(formatCompact(1.36e12), "1.36\u2009T");
    assert.equal(formatCompact(952_000), "952\u2009k");
    assert.equal(formatCompact(-1.5e9), "−1.50\u2009B");
  });

  it("picks compact rule for million+ columns and fixed decimals for smaller ranges without currency symbols", () => {
    const bigRule = columnNumberFormat([1_250_000, 9_800_000, 42_000_000]);
    assert.equal(bigRule.kind, "compact");
    assert.equal(formatWithRule(1_250_000, bigRule), "1.25\u2009M");

    const salesRule = columnNumberFormat([100, 245.5, 310.25]);
    assert.equal(salesRule.kind, "fixed");
    const formatted = formatWithRule(245.5, salesRule);
    assert.doesNotMatch(formatted, /[$€£¥]|USD/);
    assert.equal(formatted, "245.50");
  });

  it("stripInferredUnits drops guessed USD currency and percent formats on unitless columns", () => {
    const serverSuggested = {
      sales: { kind: "currency", currency: "USD", decimals: 2 },
      revenue: { kind: "currency", currency: "USD", decimals: 2 },
      margin_pct: { kind: "percent", decimals: 1 },
      units: { kind: "number", decimals: 0 },
    };
    const cleaned = stripInferredUnits(serverSuggested);
    assert.equal(cleaned.sales, undefined);
    assert.equal(cleaned.revenue, undefined);
    assert.equal(cleaned.margin_pct, undefined);
    assert.deepEqual(cleaned.units, { kind: "number", decimals: 0 });
  });

  it("recognizes calendar year columns", () => {
    assert.equal(isYearLikeColumn({ name: "year", type: "INTEGER" }, [[2020], [2021]], 0), true);
    assert.equal(isYearLikeColumn({ name: "sales", type: "DOUBLE" }, [[100.5], [200.5]], 0), false);
  });
});

describe("chart-fix.js timeline layout and card title dedupe", () => {
  it("strips per-frame title overrides on card timeline options to prevent double subtitles", () => {
    const raw = {
      baseOption: {
        title: { text: "Main Title", subtext: "Subtitle — 1980" },
        timeline: { data: ["1980", "1981"], autoPlay: true },
        grid: { bottom: 120 },
      },
      options: [
        { title: { subtext: "Subtitle — 1980" }, series: [{ data: [1] }] },
        { title: { subtext: "Subtitle — 1981" }, series: [{ data: [2] }] },
      ],
    };
    const polished = polishOption(raw, { card: true });
    assert.equal(polished.options[0].title, undefined);
    assert.equal(polished.options[1].title, undefined);
  });

  it("hideTimeline hides ECharts timeline and separates size visualMap from source note", () => {
    const raw = {
      baseOption: {
        timeline: { data: ["1980", "1981"], autoPlay: true, show: true },
        graphic: [{ type: "text", left: 16, bottom: 8, style: { text: "Source: WDI" } }],
        visualMap: [{ inRange: { symbolSize: [6, 40] }, bottom: 70 }],
        grid: { bottom: 132 },
      },
      options: [],
    };
    const out = hideTimeline(raw);
    assert.equal(out.baseOption.timeline.show, false);
    assert.equal(out.baseOption.timeline.autoPlay, false);
    assert.equal(out.baseOption.visualMap[0].bottom, 28);
    assert.equal(out.baseOption.grid.bottom, 96);
  });
});

it("continuous visual map labels are formatted compactly", () => {
  const out = polishOption({ series: [{ type: "map" }], visualMap: { min: 24261, max: 37940 } }, {});
  const fmt = out.visualMap.formatter;
  assert.equal(typeof fmt, "function");
  assert.equal(fmt(37940), "37.9k");
  assert.equal(fmt(2_500_000), "2.5M");
  assert.equal(fmt(0.345), "0.345");
  assert.equal(fmt(42.5), "42.5");
  // piecewise maps and explicit formatters are left alone
  assert.equal(polishOption({ visualMap: { type: "piecewise", pieces: [] } }, {}).visualMap.formatter, undefined);
  assert.equal(polishOption({ visualMap: { formatter: "{value}%" } }, {}).visualMap.formatter, "{value}%");
});

import { importDatesNote } from "../../web/js/format.js";

describe("import dates note", () => {
  it("names each text column read as dates with its order", () => {
    const res = { table: "t", dates: [{ column: "Order Date", order: "dmy", type: "DATE" }, { column: "US", order: "mdy", type: "DATE" }] };
    assert.equal(importDatesNote(res), "dates: Order Date day-first, US month-first");
  });
  it("is empty when no column was read as dates", () => {
    assert.equal(importDatesNote({ table: "t" }), "");
    assert.equal(importDatesNote(null), "");
  });
});
