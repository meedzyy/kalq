// Reading answers without losing digits of long whole numbers.

const TOKEN = /"[^"\\]*(?:\\.[^"\\]*)*"|-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?/g;

/**
 * JSON.parse, but a whole number that JavaScript would round (9007199254740993, a 19-digit parcel
 * number) comes back as text with every digit. Chart options keep plain numbers; texts and
 * decimal numbers are not touched.
 */
export function parseExact(text) {
  const plain = JSON.parse(text);
  if (!/\d{16}/.test(text)) return plain;
  let long = false;
  const quoted = text.replace(TOKEN, (t) => {
    if (t[0] === '"' || !/^-?\d{16,}$/.test(t) || Number.isSafeInteger(Number(t))) return t;
    long = true;
    return `"${t}"`;
  });
  return long ? merge(JSON.parse(quoted), plain) : plain;
}

function merge(exact, plain) {
  if (Array.isArray(exact)) return exact.map((v, i) => merge(v, plain[i]));
  if (exact === null || typeof exact !== "object") return exact;
  for (const k of Object.keys(exact)) exact[k] = k === "option" ? plain[k] : merge(exact[k], plain[k]);
  return exact;
}
