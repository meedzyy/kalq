// Reading answers without losing digits of long whole numbers.

/** A chart option or the amounts of a KPI tile (a parameter may have these names, too). */
const isPlain = (k, v) => v !== null && typeof v === "object" && ((k === "option" && !Array.isArray(v)) || (k === "kpi" && "spark" in v));

/** `text` with every whole number that JavaScript would round in quotes; null when there is none. */
function quoteLong(text) {
  const token = /"|-?\d[\d.eE+-]*/g;
  const parts = [];
  let done = 0;
  for (let m = token.exec(text); m; m = token.exec(text)) {
    if (m[0] === '"') {
      // To the closing quote: one with an even number of backslashes before it.
      let end = m.index;
      let slashes = 1;
      while (slashes % 2) {
        end = text.indexOf('"', end + 1);
        slashes = 0;
        while (text[end - 1 - slashes] === "\\") slashes += 1;
      }
      token.lastIndex = end + 1;
    } else if (/^-?\d{16,}$/.test(m[0]) && !Number.isSafeInteger(Number(m[0]))) {
      parts.push(text.slice(done, m.index), `"${m[0]}"`);
      done = m.index + m[0].length;
    }
  }
  return done ? parts.join("") + text.slice(done) : null;
}

/**
 * JSON.parse, but a whole number that JavaScript would round (9007199254740993, a 19-digit parcel
 * number) comes back as text with every digit. Chart options and KPI amounts keep plain numbers;
 * texts and decimal numbers are not touched.
 */
export function parseExact(text) {
  const plain = JSON.parse(text);
  if (!/\d{16}/.test(text)) return plain;
  const quoted = quoteLong(text);
  return quoted === null ? plain : merge(JSON.parse(quoted), plain);
}

function merge(exact, plain) {
  if (Array.isArray(exact)) return exact.map((v, i) => merge(v, plain[i]));
  if (exact === null || typeof exact !== "object") return exact;
  for (const k of Object.keys(exact)) exact[k] = isPlain(k, plain[k]) ? plain[k] : merge(exact[k], plain[k]);
  return exact;
}
