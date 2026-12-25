// the studio offers to copy outside files into the project when a bundle is
// refused with `outside_sources`, and never copies without the user's yes.
import { describe, it } from "node:test";
import assert from "node:assert/strict";

import { downloadBundle } from "../../web/js/bundle-flow.js";

function refusal(code, message = "2 table(s) read files outside the project") {
  const err = new Error(message);
  err.code = code;
  return err;
}

function recorder(results) {
  const calls = [];
  const download = async (path, options) => {
    calls.push({ path, options });
    const r = results.shift();
    if (r instanceof Error) throw r;
    return r;
  };
  return { calls, download };
}

describe("downloadBundle", () => {
  it("downloads directly when nothing is outside the project", async () => {
    const { calls, download } = recorder(["ok"]);
    let asked = 0;
    const out = await downloadBundle({ download, confirm: () => (asked++, true) });
    assert.equal(out, "downloaded");
    assert.equal(asked, 0);
    assert.equal(calls.length, 1);
    assert.equal(calls[0].path, "/api/bundle");
    assert.equal(calls[0].options.method, "GET");
  });

  it("asks before copying outside files, then posts copy_outside", async () => {
    const { calls, download } = recorder([refusal("outside_sources"), "ok"]);
    const prompts = [];
    const out = await downloadBundle({
      download,
      confirm: (msg) => (prompts.push(msg), true),
    });
    assert.equal(out, "copied");
    assert.equal(prompts.length, 1);
    assert.match(prompts[0], /outside the project/);
    assert.match(prompts[0], /[Cc]opy/);
    assert.equal(calls.length, 2);
    assert.equal(calls[1].path, "/api/bundle");
    assert.equal(calls[1].options.method, "POST");
    assert.deepEqual(JSON.parse(calls[1].options.body), { copy_outside: true });
  });

  it("copies nothing when the user declines", async () => {
    const { calls, download } = recorder([refusal("outside_sources")]);
    const out = await downloadBundle({ download, confirm: () => false });
    assert.equal(out, "declined");
    assert.equal(calls.length, 1);
  });

  it("rethrows other errors without asking", async () => {
    const { download } = recorder([refusal("read_only", "read-only project")]);
    let asked = 0;
    await assert.rejects(
      downloadBundle({ download, confirm: () => (asked++, true) }),
      /read-only/,
    );
    assert.equal(asked, 0);
  });
});
