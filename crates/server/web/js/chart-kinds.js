// Field kinds for the chart builder: infer what a column *is* (number, category, time, location),
// decide which wells accept it, pick the best well for a double-clicked field, and suggest visuals.
// Pure functions, no DOM: shared by the builder and the Node unit tests.

/** @typedef {"number"|"category"|"time"|"boolean"|"country"|"latitude"|"longitude"|"text"} FieldKind */
/** @typedef {{ name: string, type: string, kind: FieldKind, role: "measure"|"dimension" }} FieldInfo */

const YEARISH = /^(year|yr|fiscal_?year|fy|period|month|quarter|week|day|date|time|season|vintage|cohort|hour)$|(_|\b)(year|yr|date)$/i;
const LAT = /^(lat|latitude|lat_deg|y_lat)$|(_|\b)(lat|latitude)$/i;
const LON = /^(lon|lng|long|longitude|lon_deg|x_lon)$|(_|\b)(lon|lng|longitude)$/i;
const COUNTRY = /^(country|countries|nation|iso_?3|iso_?a3|iso_?code|iso|country_?(name|code|iso)?|geo_?country)$|(_|\b)country$/i;

export const KIND_KEYS = ["number", "category", "time", "boolean", "country", "latitude", "longitude", "text"];

/** Section a kind belongs to in the Data pane. */
export function sectionOf(kind, role) {
  if (kind === "time") return "time";
  if (kind === "country" || kind === "latitude" || kind === "longitude") return "location";
  if (role === "measure" || kind === "number") return "measures";
  return "dimensions";
}

export const SECTIONS = [
  ["measures", "Measures"],
  ["dimensions", "Dimensions"],
  ["time", "Time"],
  ["location", "Location"],
];

/** Infer a field's kind from its SQL type and name (used when /api/fields/kinds is unavailable). */
export function inferKind(col) {
  const name = String(col?.name || "");
  const t = String(col?.type || "").toUpperCase();
  if (/DATE|TIMESTAMP|TIME/.test(t)) return "time";
  if (/BOOL/.test(t)) return "boolean";
  if (/INT|DOUBLE|FLOAT|REAL|DECIMAL|NUMERIC|HUGEINT/.test(t)) {
    if (LAT.test(name)) return "latitude";
    if (LON.test(name)) return "longitude";
    if (/INT/.test(t) && YEARISH.test(name)) return "time";
    return "number";
  }
  if (COUNTRY.test(name)) return "country";
  return "category";
}

function roleFor(kind) {
  return kind === "number" ? "measure" : "dimension";
}

/**
 * Merge the server's kinds (if any) with the column list; every column gets a FieldInfo.
 * @param {Array<{name:string,type?:string}>} columns
 * @param {Array<{name:string,type?:string,kind?:string,role?:string}>|null} server
 * @returns {FieldInfo[]}
 */
export function fieldInfos(columns, server) {
  const byName = new Map((Array.isArray(server) ? server : []).map((f) => [f?.name, f]));
  return (columns || []).map((c) => {
    const s = byName.get(c.name);
    const inferred = inferKind(c);
    let kind = s && KIND_KEYS.includes(s.kind) ? s.kind : inferred;
    // a numeric column named like a coordinate is a coordinate even if the server only says "number"
    const coord = kind === "number" && (inferred === "latitude" || inferred === "longitude");
    if (coord) kind = inferred;
    const role = !coord && s && (s.role === "measure" || s.role === "dimension") ? s.role : roleFor(kind);
    return { name: c.name, type: c.type || s?.type || "", kind, role };
  });
}

/**
 * How well a field fits a well: "ok" (accepted) or "no" (rejected).
 * @param {FieldKind} fieldKind
 * @param {string} wellKind any|number|category|time|country|latitude|longitude
 */
export function compat(fieldKind, wellKind) {
  if (!wellKind || wellKind === "any") return "ok";
  switch (wellKind) {
    case "number":
      return fieldKind === "number" || fieldKind === "latitude" || fieldKind === "longitude" ? "ok" : "no";
    case "category":
      return fieldKind === "number" ? "no" : "ok";
    case "time":
      return fieldKind === "time" || fieldKind === "number" ? "ok" : "no";
    case "country":
      return fieldKind === "country" || fieldKind === "category" || fieldKind === "text" ? "ok" : "no";
    case "latitude":
      return fieldKind === "latitude" || fieldKind === "number" ? "ok" : "no";
    case "longitude":
      return fieldKind === "longitude" || fieldKind === "number" ? "ok" : "no";
    default:
      return fieldKind === wellKind ? "ok" : "no";
  }
}

/** Specificity score: exact kind matches beat generic acceptance. */
function fitScore(fieldKind, wellKind) {
  if (compat(fieldKind, wellKind) !== "ok") return -1;
  if (wellKind === fieldKind) return 3;
  if (wellKind === "country" && fieldKind !== "country") return 1;
  if ((wellKind === "latitude" || wellKind === "longitude") && fieldKind === "number") return 0;
  if (wellKind === "time" && fieldKind === "number") return 0;
  if (wellKind === "any") return 1;
  return 2;
}

/**
 * Best empty well for a field: the most specific compatible well, required wells first.
 * @param {FieldKind} fieldKind
 * @param {Array<{id:string,kind:string,required?:boolean,multi?:boolean,extra?:boolean}>} wells
 * @param {(id:string)=>boolean} isFilled
 * @returns {string|null}
 */
export function bestWell(fieldKind, wells, isFilled) {
  let best = null;
  let bestScore = -Infinity;
  wells.forEach((w, i) => {
    if (!w.multi && isFilled(w.id)) return;
    const s = fitScore(fieldKind, w.kind);
    if (s < 0) return;
    // play axes only take a field when it is clearly time; never steal a number for animation
    if (w.id === "time" && fieldKind !== "time") return;
    // optional "More fields" wells only take a field when no main well fits
    // an optional play axis animates the chart: a date belongs on the X axis first
    const playPenalty = w.id === "time" && !w.required ? 50 : 0;
    const score = s * 10 + (w.required ? 5 : 0) - (w.extra ? 100 : 0) - playPenalty - i * 0.1;
    if (score > bestScore) {
      bestScore = score;
      best = w.id;
    }
  });
  return best;
}

/**
 * Up to `max` one-click visuals for a set of fields.
 * Each: `{ mark, label, enc: { channel: field | field[] } }`.
 * @param {FieldInfo[]} picked fields the user selected or dragged (in order)
 * @param {FieldInfo[]} all every field of the source, used to complete a suggestion
 */
export function suggestVisuals(picked, all = [], max = 4) {
  const pool = picked.length ? picked : [];
  const by = (k) => pool.filter((f) => f.kind === k);
  const nums = by("number");
  const cats = pool.filter((f) => f.kind === "category" || f.kind === "boolean" || f.kind === "text");
  const times = by("time");
  const countries = by("country");
  const lat = pool.find((f) => f.kind === "latitude") || (pool.length ? all.find((f) => f.kind === "latitude") : null);
  const lon = pool.find((f) => f.kind === "longitude") || (pool.length ? all.find((f) => f.kind === "longitude") : null);
  const out = [];
  const push = (mark, label, enc) => {
    if (out.length >= max || out.some((o) => o.mark === mark)) return;
    out.push({ mark, label, enc });
  };
  const pickedLatLon = pool.some((f) => f.kind === "latitude" || f.kind === "longitude");
  if (pickedLatLon && lat && lon) {
    const size = nums[0];
    push("geo_scatter", "Map points", { latitude: lat.name, longitude: lon.name, ...(size ? { size: size.name } : {}) });
    push("globe", "Globe", { latitude: lat.name, longitude: lon.name, ...(size ? { size: size.name } : {}) });
  }
  if (countries.length && nums.length) {
    push("choropleth", `${nums[0].name} by ${countries[0].name}`, { geo: countries[0].name, color: nums[0].name });
  }
  if (times.length && nums.length) {
    push("line", `${nums[0].name} over ${times[0].name}`, { x: times[0].name, y: nums[0].name });
    push("area", `${nums[0].name} over ${times[0].name} (area)`, { x: times[0].name, y: nums[0].name });
  }
  if (cats.length >= 2 && nums.length) {
    push("heatmap", `${nums[0].name} by ${cats[0].name} × ${cats[1].name}`, { x: cats[0].name, y: cats[1].name, color: nums[0].name });
  }
  if (nums.length >= 3) {
    push("scatter3d", `3D: ${nums[0].name}, ${nums[1].name}, ${nums[2].name}`, { x: nums[0].name, y: nums[1].name, z: nums[2].name });
  }
  const dim = cats[0] || countries[0];
  if (dim && nums.length) {
    push("bar", `${nums[0].name} by ${dim.name}`, { x: dim.name, y: nums[0].name });
    push("donut", `Share of ${nums[0].name} by ${dim.name}`, { x: dim.name, y: nums[0].name });
  }
  if (nums.length >= 2) {
    push("scatter", `${nums[1].name} vs ${nums[0].name}`, { x: nums[0].name, y: nums[1].name });
  }
  if (nums.length === 1 && !dim && !times.length) {
    push("histogram", `Distribution of ${nums[0].name}`, { x: nums[0].name });
  }
  if (times.length && !nums.length) {
    push("bar", `Rows per ${times[0].name}`, { x: times[0].name });
  }
  if (dim && !nums.length) {
    push("bar", `Rows by ${dim.name}`, { x: dim.name, y: dim.name, aggregate: "count" });
  }
  return out;
}

/** Short glyph shown on a field pill for its kind. */
export const KIND_GLYPH = {
  number: "#",
  category: "Aa",
  text: "Aa",
  boolean: "✓",
  time: "◷",
  country: "◍",
  latitude: "↕",
  longitude: "↔",
};

export const KIND_NAME = {
  number: "Number",
  category: "Category",
  text: "Text",
  boolean: "True/false",
  time: "Date / time",
  country: "Country",
  latitude: "Latitude",
  longitude: "Longitude",
};
