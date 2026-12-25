// kalq JavaScript (node) kernel runner. Same framing as the Python runner. Uses `apache-arrow` for
// Arrow IPC when resolvable; otherwise tables travel as JSON row arrays (fine for small tables).
const fs = require("fs");
const vm = require("vm");
const path = require("path");

let arrow = null;
try { arrow = require("apache-arrow"); } catch (_) {
  try { arrow = require(require.resolve("apache-arrow", { paths: [process.cwd()] })); } catch (_) { arrow = null; }
}

function writeAll(fd, buf) {
  let off = 0;
  while (off < buf.length) {
    try { off += fs.writeSync(fd, buf, off, buf.length - off); }
    catch (e) { if (e.code !== "EAGAIN") throw e; }
  }
}
function send(obj) {
  const data = Buffer.from(JSON.stringify(obj));
  const head = Buffer.alloc(4); head.writeUInt32BE(data.length);
  writeAll(1, Buffer.concat([head, data]));
}

let captured = [];
const cap = (...a) => { captured.push(a.map(x => typeof x === "string" ? x : require("util").inspect(x)).join(" ") + "\n"); };
const consoleStub = { log: cap, info: cap, debug: cap, warn: cap, error: cap };
process.stdout.write = (s) => { captured.push(String(s)); return true; };

const kalq = {
  tables: {}, _outputs: {}, _result: undefined, _has: false,
  output(name, t) { this._outputs[String(name)] = t; },
  result(v) { this._result = v; this._has = true; },
  // kalq.chart(optionOrSpec): an ECharts option, or a chart spec {mark, encodings, source:{table|sql}};
  // the notebook renders the returned value inline.
  chart(optionOrSpec) {
    if (!optionOrSpec || typeof optionOrSpec !== "object" || Array.isArray(optionOrSpec)) {
      throw new TypeError("kalq.chart expects an ECharts option or chart spec object");
    }
    const value = { __kalq_chart__: jsonSafe(optionOrSpec) };
    this.result(value);
    return value;
  },
};
const ctx = vm.createContext({ console: consoleStub, kalq, require, setTimeout, clearTimeout, setInterval, clearInterval, process, Buffer });

function jsonSafe(v) {
  if (v === undefined) return null;
  try { return JSON.parse(JSON.stringify(v, (_, x) => typeof x === "bigint" ? Number(x) : x)); } catch (_) { return null; }
}

async function run(req) {
  captured = []; kalq.tables = {}; kalq._outputs = {}; kalq._result = undefined; kalq._has = false;
  for (const t of req.inputs || []) {
    if (t.format === "ipc") {
      if (!arrow) throw new Error("apache-arrow not available");
      kalq.tables[t.name] = arrow.tableFromIPC(fs.readFileSync(t.path));
    } else {
      kalq.tables[t.name] = JSON.parse(fs.readFileSync(t.path, "utf8"));
    }
  }
  let value;
  try {
    value = vm.runInContext(req.code, ctx, { filename: "<cell>" });
    if (value && typeof value.then === "function") value = await value;
  } catch (e) {
    return { ok: false, error: String(e && e.name ? e.name + ": " + e.message : e), traceback: String(e && e.stack || ""), stdout: captured.join("") };
  }
  if (kalq._has) value = kalq._result;
  const outputs = [];
  let i = 0;
  for (const [name, t] of Object.entries(kalq._outputs)) {
    if (arrow && req.arrow && t && t.schema) {
      const p = path.join(req.outdir, `out_${i}.arrow`);
      fs.writeFileSync(p, arrow.tableToIPC(t, "file"));
      outputs.push({ name, path: p, format: "ipc" });
    } else {
      const rows = Array.isArray(t) ? t : (t && typeof t.toArray === "function" ? t.toArray().map(r => r.toJSON ? r.toJSON() : r) : []);
      const p = path.join(req.outdir, `out_${i}.json`);
      fs.writeFileSync(p, JSON.stringify(rows, (_, x) => typeof x === "bigint" ? Number(x) : x));
      outputs.push({ name, path: p, format: "json" });
    }
    i++;
  }
  return { ok: true, stdout: captured.join(""), value: jsonSafe(value), outputs };
}

send({ op: "ready", version: "node " + process.version, arrow: !!arrow });

let buf = Buffer.alloc(0);
let chain = Promise.resolve();
process.stdin.on("data", (d) => {
  buf = Buffer.concat([buf, d]);
  for (;;) {
    if (buf.length < 4) return;
    const n = buf.readUInt32BE(0);
    if (buf.length < 4 + n) return;
    const req = JSON.parse(buf.subarray(4, 4 + n).toString());
    buf = buf.subarray(4 + n);
    chain = chain.then(async () => {
      if (req.op === "shutdown") process.exit(0);
      if (req.op === "ping") return send({ id: req.id, ok: true });
      let resp;
      try { resp = await run(req); } catch (e) { resp = { ok: false, error: String(e), traceback: String(e && e.stack || "") }; }
      resp.id = req.id; send(resp);
    });
  }
});
process.stdin.on("end", () => process.exit(0));
