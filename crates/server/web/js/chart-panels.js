// Popover panels for the chart builder: encoding settings, style, story (annotations), export.

import { MARKS_3D } from "./chart-marks.js";
import { checkEl, numberEl, row, section, selectEl, textEl } from "./popover.js";
import { toast } from "./api.js";
import { SVG_3D_NOTE } from "./chart-export.js";

export const TIMEUNITS = [
  ["year", "year"],
  ["quarter", "quarter"],
  ["month", "month"],
  ["week", "week"],
  ["day", "day"],
  ["hour", "hour"],
  ["dayofweek", "day of week"],
  ["monthofyear", "month of year"],
];

const AGGS = [
  ["", "Auto"],
  ["none", "Raw (no aggregation)"],
  ["sum", "Sum"],
  ["mean", "Mean"],
  ["count", "Count"],
  ["min", "Min"],
  ["max", "Max"],
  ["median", "Median"],
];

const SCHEMES = [
  ["", "Default"],
  ["viridis", "Viridis"],
  ["magma", "Magma"],
  ["vibrant", "Vibrant"],
  ["pastel", "Pastel"],
  ["colorblind", "Colour-blind safe"],
  ["earth", "Earth"],
  ["monochrome", "Monochrome"],
];

const NO_SCALE = new Set(["facet_row", "facet_col", "shape", "time", "geo", "latitude", "longitude"]);

function title(box, text, sub) {
  const h = document.createElement("div");
  h.className = "kpop-title";
  h.textContent = text;
  if (sub) {
    const s = document.createElement("span");
    s.className = "muted";
    s.textContent = ` ${sub}`;
    h.appendChild(s);
  }
  box.appendChild(h);
}

/** Per-channel settings: aggregate, time unit, scale, sort, label; colour scale and top-N on colour/x. */
export function encodingPanel(box, b, ch) {
  const e = b.s.enc[ch];
  if (!e) return;
  const col = b.columns.find((c) => c.name === e.field);
  const isDate = /DATE|TIMESTAMP/.test(String(col?.type || "").toUpperCase());
  const redo = (shelves = false) => b.changed({ shelves });
  title(box, e.field, `on ${ch.replace("_", " ")}`);
  if (ch === "geo") {
    const n = document.createElement("div");
    n.className = "muted kpop-note";
    n.textContent = "Country names (\"France\") or ISO-3 codes (\"FRA\") both work.";
    box.appendChild(n);
  }

  if (ch === "facet_row" || ch === "facet_col") facetScalePanel(box, b);

  if (!["facet_row", "facet_col", "shape", "time", "geo", "latitude", "longitude"].includes(ch)) {
    box.appendChild(
      row(
        "Aggregate",
        selectEl(AGGS, e.aggregate || "", (v) => {
          if (v) e.aggregate = v;
          else delete e.aggregate;
          if (ch === "y") b.s.yAgg = v || "sum";
          redo(true);
        }, "Aggregate")
      )
    );
  }
  if (isDate || ch === "time") {
    box.appendChild(
      row(
        "Time unit",
        selectEl([["", "None"], ...TIMEUNITS], e.timeunit || "", (v) => {
          if (v) e.timeunit = v;
          else delete e.timeunit;
          redo(true);
        }, "Time unit")
      )
    );
  }
  if (!NO_SCALE.has(ch)) {
    box.appendChild(section("Scale"));
    e.scale = e.scale || {};
    box.appendChild(
      row("Type", selectEl(["auto", "linear", "log", "sqrt"], e.scale.type || "auto", (v) => {
        e.scale.type = v;
        redo();
      }, "Scale type"))
    );
    box.appendChild(
      row("Reverse", checkEl(e.scale.reverse, (v) => {
        e.scale.reverse = v || undefined;
        redo();
      }, "Reverse scale"), "Flip the direction, for example to show depth increasing downward")
    );
    box.appendChild(
      row("Include zero", selectEl([["", "Auto"], ["true", "Yes"], ["false", "No"]], e.scale.zero === undefined ? "" : String(e.scale.zero), (v) => {
        e.scale.zero = v === "" ? undefined : v === "true";
        redo();
      }, "Include zero"))
    );
  }
  box.appendChild(section("Labels"));
  box.appendChild(
    row("Sort", selectEl([["", "Default"], ["asc", "Ascending"], ["desc", "Descending"]], e.sort || "", (v) => {
      if (v) e.sort = v;
      else delete e.sort;
      redo();
    }, "Sort"))
  );
  box.appendChild(
    row("Title", textEl(e.title, (v) => {
      e.title = v || undefined;
      redo();
    }, e.field, "Axis or legend title"))
  );

  if (ch === "color") colorPanel(box, b);
  if (ch === "color" || ch === "x") topNPanel(box, b, ch);
}

/** Shared or independent X and Y scales across the small multiples; writes facet_opts.shared_x/shared_y. */
export function facetScalePanel(box, b) {
  const fo = b.s.facet_opts;
  box.appendChild(section("Scales across panels"));
  const status = document.createElement("div");
  status.className = "muted facet-scale-status";
  status.setAttribute("role", "status");
  const sync = () => {
    const mode = (v) => (v === false ? "independent" : "shared");
    status.textContent = `X is ${mode(fo.shared_x)}, Y is ${mode(fo.shared_y)}.`;
  };
  const toggle = (label, key, hint) =>
    box.appendChild(
      row(
        label,
        selectEl(
          [
            ["shared", "Shared (comparable)"],
            ["independent", "Independent (fit each panel)"],
          ],
          fo[key] === false ? "independent" : "shared",
          (v) => {
            fo[key] = v === "shared";
            sync();
            b.changed();
          },
          label
        ),
        hint
      )
    );
  toggle("X scale", "shared_x", "Shared keeps every panel on the same X range");
  toggle("Y scale", "shared_y", "Independent lets each panel use its own Y range");
  box.appendChild(status);
  sync();
}

/** Colour-scale control: auto/categorical/sequential/diverging, scheme, midpoint. */
export function colorPanel(box, b) {
  const cs = b.s.color_scale;
  box.appendChild(section("Colour scale"));
  const midRow = row(
    "Midpoint",
    numberEl(cs.mid, (v) => {
      cs.mid = v;
      b.changed();
    }, { step: "any", placeholder: "e.g. 0" }, "Diverging midpoint")
  );
  const sync = () => {
    midRow.hidden = cs.type !== "diverging";
  };
  box.appendChild(
    row("Type", selectEl([["auto", "Auto (text: categories, numbers: gradient)"], "categorical", "sequential", "diverging"], cs.type || "auto", (v) => {
      cs.type = v;
      sync();
      b.changed();
    }, "Colour scale type"))
  );
  box.appendChild(
    row("Scheme", selectEl(SCHEMES, cs.scheme || "", (v) => {
      cs.scheme = v || undefined;
      b.changed();
    }, "Colour scheme"))
  );
  box.appendChild(midRow);
  sync();
}

function topNPanel(box, b, ch) {
  box.appendChild(section("Many categories"));
  const t = b.s.top_n && b.s.top_n.channel === ch ? b.s.top_n : null;
  const upd = (patch) => {
    const cur = b.s.top_n && b.s.top_n.channel === ch ? b.s.top_n : { channel: ch, other_label: "Other" };
    const next = { ...cur, ...patch };
    b.s.top_n = next.n > 0 ? next : null;
    b.changed();
  };
  box.appendChild(
    row("Show top", numberEl(t?.n, (v) => upd({ n: v }), { min: 1, step: 1, placeholder: "all" }, "Top N"), "Keep the N largest groups (by the Y total) and collapse the rest")
  );
  box.appendChild(row("Group rest as", textEl(t?.other_label ?? "Other", (v) => upd({ other_label: v || "Other" }), "Other", "Other label")));
}

/** Point size, opacity, line width, smooth, stack, labels; facet axes; 3D camera. */
export function stylePanel(box, b) {
  const st = b.s.style;
  const set = (k) => (v) => {
    st[k] = v === false ? undefined : v;
    b.changed();
  };
  title(box, "Format", "how the marks look");
  box.appendChild(row("Point size", numberEl(st.point_size, set("point_size"), { min: 1, max: 80, step: 1, placeholder: "auto" }, "Point size")));
  box.appendChild(row("Opacity", numberEl(st.opacity, set("opacity"), { min: 0.05, max: 1, step: 0.05, placeholder: "1" }, "Opacity")));
  box.appendChild(row("Line width", numberEl(st.line_width, set("line_width"), { min: 0.5, max: 12, step: 0.5, placeholder: "auto" }, "Line width")));
  box.appendChild(row("Smooth lines", checkEl(st.smooth, set("smooth"), "Smooth lines")));
  box.appendChild(row("Stack series", checkEl(st.stack, set("stack"), "Stack series")));
  box.appendChild(row("Value labels", checkEl(st.show_labels, set("show_labels"), "Value labels")));

  if (b.s.enc.facet_row || b.s.enc.facet_col) {
    box.appendChild(section("Small multiples"));
    const fo = b.s.facet_opts;
    const fset = (k) => (v) => {
      fo[k] = v;
      b.changed();
    };
    box.appendChild(row("Share X axis", checkEl(fo.shared_x ?? true, fset("shared_x"), "Share X axis")));
    box.appendChild(row("Share Y axis", checkEl(fo.shared_y ?? true, fset("shared_y"), "Share Y axis")));
    box.appendChild(row("Columns", numberEl(fo.columns, fset("columns"), { min: 1, max: 12, step: 1, placeholder: "auto" }, "Facet columns")));
  }
  if (MARKS_3D.has(b.s.mark)) {
    box.appendChild(section(b.s.mark === "globe" ? "Globe camera" : "3D camera"));
    const v = b.s.view3d;
    const vset = (k) => (val) => {
      v[k] = val === false ? undefined : val;
      b.changed();
    };
    box.appendChild(row("Tilt (alpha)", numberEl(v.alpha, vset("alpha"), { min: -90, max: 90, step: 5, placeholder: "20" }, "Camera alpha")));
    box.appendChild(row("Rotate (beta)", numberEl(v.beta, vset("beta"), { min: -180, max: 180, step: 5, placeholder: "40" }, "Camera beta")));
    box.appendChild(row("Distance", numberEl(v.distance, vset("distance"), { min: 40, max: 400, step: 10, placeholder: "150" }, "Camera distance")));
    box.appendChild(row("Auto-rotate", checkEl(v.auto_rotate, vset("auto_rotate"), "Auto-rotate")));
  }
}

/** Subtitle, source note and the annotations editor. */
export function storyPanel(box, b) {
  title(box, "Story", "the words around the data");
  box.appendChild(row("Subtitle", textEl(b.s.subtitle, (v) => {
    b.s.subtitle = v;
    b.changed();
  }, "One line that frames the chart", "Subtitle")));
  box.appendChild(row("Source note", textEl(b.s.source_note, (v) => {
    b.s.source_note = v;
    b._renderNote();
    b.changed();
  }, "e.g. USGS, 2000–2024", "Source note")));

  box.appendChild(section("Annotations"));
  const list = document.createElement("div");
  list.className = "anno-list";
  box.appendChild(list);
  const renderList = () => {
    list.innerHTML = "";
    if (!b.s.annotations.length) {
      const none = document.createElement("div");
      none.className = "muted";
      none.textContent = "None yet. Add one below, or click a point on the chart.";
      list.appendChild(none);
    }
    b.s.annotations.forEach((a, i) => {
      const r = document.createElement("div");
      r.className = "anno-row";
      const desc = document.createElement("span");
      const at = [a.x, a.y, a.x2].filter((v) => v !== undefined && v !== null).join(" → ");
      desc.textContent = `${a.kind} ${at}`;
      const label = textEl(a.label, (v) => {
        a.label = v;
        b.changed();
      }, "label", "Annotation label");
      const rm = document.createElement("button");
      rm.type = "button";
      rm.className = "btn btn-ghost btn-sm";
      rm.textContent = "×";
      rm.setAttribute("aria-label", `Remove annotation ${i + 1}`);
      rm.addEventListener("click", () => {
        b.s.annotations.splice(i, 1);
        renderList();
        b.changed();
      });
      r.append(desc, label, rm);
      list.appendChild(r);
    });
  };
  renderList();

  const form = document.createElement("div");
  form.className = "anno-form";
  const kind = selectEl([["point", "Point"], ["xline", "Vertical line (x)"], ["yline", "Horizontal line (y)"], ["band", "Band (x to x2)"], ["text", "Text"]], "point", () => show(), "Annotation type");
  const x = textEl("", () => {}, "x value", "x value");
  const y = textEl("", () => {}, "y value", "y value");
  const x2 = textEl("", () => {}, "x2 (band end)", "band end");
  const label = textEl("", () => {}, "label", "label");
  const color = document.createElement("input");
  color.type = "color";
  color.value = "#c76b5d";
  color.setAttribute("aria-label", "Annotation colour");
  const add = document.createElement("button");
  add.type = "button";
  add.className = "btn btn-secondary btn-sm";
  add.textContent = "Add annotation";
  const show = () => {
    const k = kind.value;
    x.hidden = k === "yline";
    y.hidden = !["point", "yline", "text"].includes(k);
    x2.hidden = k !== "band";
  };
  const val = (v) => {
    const t = v.trim();
    return t !== "" && Number.isFinite(Number(t)) ? Number(t) : t;
  };
  add.addEventListener("click", () => {
    const k = kind.value;
    const a = { kind: k, label: label.value.trim() || undefined, color: color.value };
    if (!x.hidden && x.value.trim()) a.x = val(x.value);
    if (!y.hidden && y.value.trim()) a.y = val(y.value);
    if (!x2.hidden && x2.value.trim()) a.x2 = val(x2.value);
    const need = { point: a.x !== undefined && a.y !== undefined, xline: a.x !== undefined, yline: a.y !== undefined, band: a.x !== undefined && a.x2 !== undefined, text: !!a.label };
    if (!need[k]) {
      label.setCustomValidity("Fill in the values this annotation needs");
      label.reportValidity();
      label.setCustomValidity("");
      return;
    }
    b.s.annotations.push(a);
    x.value = y.value = x2.value = label.value = "";
    renderList();
    b.changed();
  });
  form.append(kind, x, y, x2, label, color, add);
  show();
  box.appendChild(form);

  const click = document.createElement("label");
  click.className = "kpop-row";
  const cb = checkEl(b.annotateMode, (v) => {
    b.annotateMode = v;
    b.canvasEl.style.cursor = v ? "crosshair" : "";
  }, "Click a point to annotate");
  click.append(cb, Object.assign(document.createElement("span"), { textContent: "Click a point on the chart to annotate it" }));
  box.appendChild(click);
}

/** Per-chart export menu. 3D charts cannot be vector-exported (WebGL), so they offer a hi-res PNG instead. */
export function exportPanel(box, b, close) {
  title(box, "Export this chart");
  const is3d = MARKS_3D.has(b.s.mark);
  const items = [
    ["html", "Interactive HTML", "Standalone page, opens offline", ""],
    ["png", "PNG image", "2x resolution", ""],
    ["png3x", "PNG, high resolution (3x)", "For print and slides; works for every chart, including 3D", ""],
    ["svg", "SVG vector", is3d ? "Not available for 3D charts (WebGL is raster); use the 3x PNG" : "Scales without blur, editable", is3d ? SVG_3D_NOTE : ""],
  ];
  for (const [kind, name, desc, blocked] of items) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "kpop-item";
    btn.dataset.export = kind;
    btn.innerHTML = "<b></b><small></small>";
    btn.querySelector("b").textContent = name;
    btn.querySelector("small").textContent = desc;
    if (blocked) {
      btn.setAttribute("aria-disabled", "true");
      btn.classList.add("is-disabled");
      btn.title = blocked;
    }
    btn.addEventListener("click", () => {
      if (blocked) return toast(blocked, "error");
      close();
      b.exportAs(kind);
    });
    box.appendChild(btn);
  }
}
