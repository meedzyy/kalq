// Reading answers without losing digits of long whole numbers.

/**
 * JSON.parse, but a whole number that JavaScript would round (9007199254740993, a 19-digit parcel
 * number) comes back as text with every digit. Texts and decimal numbers are not touched.
 */
export function parseExact(text) {
  if (!/\d{16}/.test(text)) return JSON.parse(text);
  const token = /"(?:[^"\\]|\\.)*"|-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?/g;
  return JSON.parse(text.replace(token, (t) => (/^-?\d{16,}$/.test(t) && !Number.isSafeInteger(Number(t)) ? `"${t}"` : t)));
}
