// Whole numbers that JavaScript would round reach the page with every digit.
import { describe, it } from "node:test";
import assert from "node:assert/strict";

import { parseExact } from "../../web/js/exact-json.js";
import { formatFull, importWarningsNote } from "../../web/js/format.js";

describe("parseExact", () => {
  it("keeps every digit of a long whole number, as text", () => {
    const r = parseExact('{"rows":[[9007199254740993,-1234567890123456789,4111111111111111]]}');
    assert.deepEqual(r.rows, [["9007199254740993", "-1234567890123456789", 4111111111111111]]);
  });
  it("leaves texts, decimal numbers and exponents as they are", () => {
    const s = '{"9007199254740993":"id 9007199254740993, \\"9007199254740993\\" \\\\","x":0.12345678901234567,"y":1.5e+300,"z":-12345678901234567.25}';
    assert.deepEqual(parseExact(s), JSON.parse(s));
  });
  it("reads very long texts, and leaves chart options as numbers", () => {
    const r = parseExact(`{"t":"${"1".repeat(9e6)}","id":9007199254740993,"option":{"v":9007199254740994}}`);
    assert.equal(r.t.length, 9e6);
    assert.equal(r.id, "9007199254740993");
    assert.equal(r.option.v, 9007199254740994);
    const t = parseExact(JSON.stringify({ note: "\n\\\"".repeat(2e6), kpi: { value: 9007199254740994, spark: [] }, id: "x" }).replace('"x"', "12345678901234567890"));
    assert.equal(t.note.length, 6e6);
    assert.equal(t.kpi.value, 9007199254740994);
    assert.equal(t.id, "12345678901234567890");
    assert.equal(parseExact('{"params":{"kpi":9007199254740993}}').params.kpi, "9007199254740993");
  });
  it("is JSON.parse for everything else, faults included", () => {
    assert.deepEqual(parseExact('{"a":[1,2.5,null,true]}'), { a: [1, 2.5, null, true] });
    assert.throws(() => parseExact("<html>12345678901234567890</html>"), SyntaxError);
  });
});

describe("numbers and warnings on the page", () => {
  it("shows a 13-digit whole number in full", () => {
    assert.equal(formatFull(1000000000001).replace(/\D/g, ""), "1000000000001");
    assert.equal(formatFull(38558.969999999994).replace(/\D/g, ""), "3855897");
  });
  it("names the columns an import warns about", () => {
    assert.equal(importWarningsNote({ warnings: ["table 'a', column 'id': rounded", "other"] }), "column 'id': rounded");
    assert.equal(importWarningsNote({}), "");
  });
});
