// Whole numbers that JavaScript would round reach the page with every digit.
import { describe, it } from "node:test";
import assert from "node:assert/strict";

import { parseExact } from "../../web/js/exact-json.js";

describe("parseExact", () => {
  it("keeps every digit of a long whole number, as text", () => {
    const r = parseExact('{"rows":[[9007199254740993,-1234567890123456789,4111111111111111]]}');
    assert.deepEqual(r.rows, [["9007199254740993", "-1234567890123456789", 4111111111111111]]);
  });
  it("leaves texts, decimal numbers and exponents as they are", () => {
    const s = '{"9007199254740993":"id 9007199254740993, \\"9007199254740993\\" \\\\","x":0.12345678901234567,"y":1.5e+300,"z":-12345678901234567.25}';
    assert.deepEqual(parseExact(s), JSON.parse(s));
  });
  it("is JSON.parse for everything else, faults included", () => {
    assert.deepEqual(parseExact('{"a":[1,2.5,null,true]}'), { a: [1, 2.5, null, true] });
    assert.throws(() => parseExact("<html>12345678901234567890</html>"), SyntaxError);
  });
});
