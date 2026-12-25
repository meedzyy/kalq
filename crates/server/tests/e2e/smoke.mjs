#!/usr/bin/env node
// Playwright E2E smoke test for Kalq Studio.
// Starts `kalq-studio` on a temp project with a CSV, runs SUMIFS in the formula bar,
// builds & saves a bar chart in Chart Builder, and screenshots all 4 tabs.

import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, "../../../..");
const screenshotsDir = path.join(__dirname, "screenshots");
fs.mkdirSync(screenshotsDir, { recursive: true });

const studioBin = path.join(repoRoot, "target/debug/kalq-studio");
if (!fs.existsSync(studioBin)) {
  throw new Error(`kalq-studio binary not found at ${studioBin}. Run cargo build -p kalq-server first.`);
}

// Create temp project with project.yaml + data/sales.csv
const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "kalq-studio-e2e-"));

/** Stop a Studio server and wait for it to exit, so it can't still be writing into a dir we delete. */
async function stopServer(proc) {
  if (proc.exitCode !== null || proc.signalCode !== null) return;
  const exited = new Promise((resolve) => proc.once("exit", resolve));
  proc.kill("SIGTERM");
  await Promise.race([exited, new Promise((r) => setTimeout(r, 5000))]);
}
const RM = { recursive: true, force: true, maxRetries: 5, retryDelay: 200 };
fs.mkdirSync(path.join(tmpDir, "data"), { recursive: true });
fs.writeFileSync(
  path.join(tmpDir, "data/sales.csv"),
  [
    "Region,Category 1,Money Amount,Units",
    "North,YES,100,10",
    "South,NO,50,5",
    "East,YES,250,25",
    "West,YES,150,15",
    "Central,NO,80,8",
  ].join("\n") + "\n"
);
fs.writeFileSync(
  path.join(tmpDir, "project.yaml"),
  `name: DemoSales\nversion: 1\ntables:\n  - name: Sales\n    source:\n      path: data/sales.csv\n    format: csv\n    options:\n      auto_type_candidates:\n        - BIGINT\n        - DOUBLE\n        - TIME\n        - DATE\n        - TIMESTAMP\n        - TIMESTAMPTZ\n        - VARCHAR\n`
);

// Dev builds link a prebuilt libduckdb via @rpath; locate it so the binary can run outside cargo.

const pythonBin = path.join(repoRoot, "example-projects/.venv/bin/python");
const havePython = fs.existsSync(pythonBin);

function startServer(projectDir = tmpDir) {
  return new Promise((resolve, reject) => {
    const proc = spawn(studioBin, ["--project", projectDir, "--port", "0", "--no-open"], {
      stdio: ["ignore", "pipe", "pipe"],
      // No DYLD/LD library-path help on purpose: the binary must find libduckdb via its
      // embedded rpaths, as it does when launched from a terminal.
      env: (() => {
        const env = { ...process.env };
        delete env.DYLD_LIBRARY_PATH;
        delete env.DYLD_FALLBACK_LIBRARY_PATH;
        delete env.LD_LIBRARY_PATH;
        if (pythonBin) env.KALQ_PYTHON = pythonBin;
        return env;
      })(),
    });
    let out = "";
    let err = "";
    const timer = setTimeout(() => {
      proc.kill();
      reject(new Error(`kalq-studio startup timed out. stderr: ${err}`));
    }, 15000);

    proc.stdout.on("data", (chunk) => {
      out += chunk.toString();
      const match = out.match(/http:\/\/127\.0\.0\.1:\d+\/\?token=[a-f0-9]+/);
      if (match) {
        clearTimeout(timer);
        resolve({ proc, url: match[0] });
      }
    });
    proc.stderr.on("data", (chunk) => {
      err += chunk.toString();
    });
    proc.on("exit", (code) => {
      clearTimeout(timer);
      reject(new Error(`kalq-studio exited early (${code}): ${err}`));
    });
  });
}

async function setMark(page, id) {
  // the visual-type gallery lives in the Build tab of the Visualize pane; it can be collapsed
  if ((await page.getAttribute("#cb-tab-build", "aria-selected")) !== "true") await page.click("#cb-tab-build");
  if ((await page.getAttribute("#cb-mark-btn", "aria-expanded")) !== "true") await page.click("#cb-mark-btn");
  await page.click(`.mark-opt[data-mark="${id}"]`);
}

let serverProc = null;
let browser = null;

try {
  const noErrorsEarly = () => {
    if (consoleErrors.length) throw new Error(`JS errors: ${consoleErrors.join("; ")}`);
  };
  const { proc, url } = await startServer();
  serverProc = proc;
  console.log("Started kalq-studio:", url.replace(/token=.+/, "token=<redacted>"));

  browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1360, height: 860 } });

  const consoleErrors = [];
  page.on("pageerror", (e) => consoleErrors.push(e.message));

  await page.goto(url, { waitUntil: "networkidle" });

  // 1. Table Sheet: wait for grid rows to render
  await page.waitForSelector(".vgrid-row", { timeout: 10000 });
  const rowCount = await page.locator(".vgrid-row").count();
  if (rowCount !== 5) {
    throw new Error(`Expected 5 grid rows, got ${rowCount}`);
  }

  // Plugins: folder review, deny-by-default consent, live SQL/formula calls, disable, uninstall.
  await page.getByRole("button", { name: "Plugins", exact: true }).click();
  // a folder that is not a plugin gets a visible, specific validation result (not just a toast)
  await page.locator("#plugin-folder").setInputFiles(tmpDir);
  await page.locator("#plugin-folder-status[data-state='error']").waitFor({ timeout: 3000 });
  const badFolder = await page.locator("#plugin-folder-status").innerText();
  if (!/not a plugin folder/.test(badFolder) || !/plugin\.toml/.test(badFolder)) throw new Error(`invalid plugin folder message unclear: ${badFolder}`);
  await page.getByRole("button", { name: "Review plugin folder", exact: true }).click();
  if (await page.getByRole("dialog").filter({ has: page.getByRole("heading", { name: "Review plugin permissions" }) }).count()) throw new Error("invalid folder must not open the consent review");
  await page.locator("#plugin-folder").setInputFiles(path.join(repoRoot, "crates/plugins/examples/finance-udf"));
  await page.locator("#plugin-folder-status[data-state='ok']").waitFor({ timeout: 3000 });
  await page.getByRole("button", { name: "Review plugin folder", exact: true }).click();
  const consent = page.getByRole("dialog").filter({ has: page.getByRole("heading", { name: "Review plugin permissions" }) });
  const installPlugin = consent.getByRole("button", { name: "Install", exact: true });
  if (!await installPlugin.isDisabled()) throw new Error("Plugin consent must default to denied");
  for (const check of await consent.getByRole("checkbox").all()) await check.check();
  await installPlugin.click();
  await page.getByRole("button", { name: "Disable finance", exact: true }).waitFor();
  // catalog examples fit the advertised signature discount(f64, f64, i64): amount first, not 0.05
  const catalog = (await page.locator("#plugin-list pre").allInnerTexts()).join("\n");
  if (!/SELECT discount\(100(\.0)?, 0\.05, 3\)/.test(catalog) || !/=discount\(100(\.0)?, 0\.05, 3\)/.test(catalog)) throw new Error(`catalog example does not match the signature: ${catalog}`);
  if (/discount\(0\.05, 0\.05, 3\)/.test(catalog)) throw new Error("catalog still shows the misleading placeholder example");
  await page.getByRole("dialog").getByRole("button", { name: "Close", exact: true }).click();
  const pluginSql = await page.evaluate(async () => {
    const { apiFetch } = await import("/js/api.js");
    return apiFetch("/api/query", { method: "POST", body: JSON.stringify({ sql: 'SELECT discount("Money Amount",0.05,3) FROM Sales' }) });
  });
  if (Math.abs(pluginSql.rows[0][0] - 100 / 1.05 ** 3) > 1e-8) throw new Error("Live plugin SQL returned wrong value");
  await page.fill("#formula-input", '=discount([@[Money Amount]],0.05,3)');
  await page.click("#formula-run-btn");
  await page.waitForFunction(() => /86\.38/.test(document.querySelector("#formula-result-bar").textContent), null, { timeout: 10000 });
  await page.getByRole("button", { name: "Plugins", exact: true }).click();
  await page.getByRole("button", { name: "Disable finance", exact: true }).click();
  await page.getByRole("button", { name: "Enable finance", exact: true }).waitFor();
  const disabled = await page.evaluate(async () => {
    const { apiFetch } = await import("/js/api.js");
    try { await apiFetch("/api/query", { method: "POST", body: JSON.stringify({ sql: "SELECT discount(100,0.05,3)" }) }); return false; } catch { return true; }
  });
  if (!disabled) throw new Error("Disabled plugin still callable");
  await page.getByRole("button", { name: "Uninstall finance", exact: true }).click();
  await page.getByRole("button", { name: "Confirm uninstall", exact: true }).click();
  await page.getByText("No plugins installed. Select a plugin folder to begin.").waitFor();
  await page.getByRole("dialog").getByRole("button", { name: "Close", exact: true }).click();

  // Run SUMIFS formula in formula bar: 100 + 250 + 150 = 500
  const formula = '=SUMIFS(Sales[Money Amount], Sales[Category 1], "YES")';
  await page.fill("#formula-input", formula);
  await page.click("#formula-run-btn");
  await page.waitForFunction(() => document.querySelector("#formula-value-out").textContent.trim() === "500", null, { timeout: 10000 });
  const valText = (await page.locator("#formula-value-out").textContent()).trim();
  if (valText !== "500") {
    throw new Error(`Expected SUMIFS result 500, got "${valText}"`);
  }
  console.log("Formula bar SUMIFS verified:", valText);
  await page.screenshot({ path: path.join(screenshotsDir, "01-table-sheet.png") });

  // 1b. Save Col twice: calculated columns must appear on the viewed table, no calc chaining.
  const headers = async () => page.locator(".vgrid-hcell-name").allTextContents();
  async function saveCol(expr, name) {
    await page.fill("#formula-input", expr);
    await page.fill("#formula-save-name", name);
    await page.click("#formula-save-btn");
    await page.waitForFunction(
      (n) => [...document.querySelectorAll(".vgrid-hcell-name")].some((e) => e.textContent === n),
      name,
      { timeout: 10000 }
    );
  }
  await saveCol('=IF([@[Money Amount]]>100,"Big","Small")', "Size");
  await saveCol("=[@[Money Amount]]*(1-0.1)", "Net Amount");
  const hs = await headers();
  for (const h of ["Region", "Money Amount", "Size", "Net Amount"]) {
    if (!hs.includes(h)) throw new Error(`missing column ${h} after Save Col; have ${hs}`);
  }
  const tableNames = await page.locator("#table-list .nav-name").allTextContents();
  if (tableNames.length !== 1 || tableNames[0] !== "Sales") {
    throw new Error(`sidebar should list only Sales, got ${tableNames}`);
  }
  if ((await page.locator("#active-table-meta").textContent()).indexOf("6 columns") < 0) {
    throw new Error("expected 6 cols in table meta after two Save Col");
  }
  console.log("Save Col x2 verified:", hs.join(", "));

  // 1c. Friendly formula errors with suggestions
  await page.fill("#formula-input", "=SUMM([Money Amount])");
  await page.click("#formula-run-btn");
  await page.waitForFunction(() => /Did you mean SUM/.test(document.querySelector("#formula-value-out").textContent), null, { timeout: 5000 });
  console.log("Formula error hint verified");

  // 1c2. Semicolon argument separators (European Excel) are accepted
  await page.fill("#formula-input", '=SUMIFS(Sales[Money Amount];Sales[Category 1];"YES")');
  await page.click("#formula-run-btn");
  await page.waitForFunction(() => document.querySelector("#formula-value-out").textContent.trim() === "500", null, { timeout: 5000 });
  console.log("Semicolon separators verified");

  // 1c2b. Plain English offers candidate formulas with live previews (no bare #VALUE!)
  await page.fill("#formula-input", "sum of money amount");
  await page.click("#formula-run-btn");
  await page.waitForSelector("#formula-intent .fb-cand", { timeout: 5000 });
  const candText = await page.locator("#formula-intent .fb-cand").first().innerText();
  if (!/SUM\(Sales\[Money Amount\]\)/.test(candText) || /#VALUE|unexpected token/.test(candText)) throw new Error(`NL candidates unfriendly: ${candText}`);
  await page.locator("#formula-intent .fb-use").first().click();
  await page.waitForFunction(() => document.querySelector("#formula-value-out").textContent.trim() === "630", null, { timeout: 5000 });
  console.log("Natural-language formula candidates verified");

  // 1c3. Column Stats for a saved calculated column
  await page.locator(".vgrid-hcell", { hasText: "Net Amount" }).click();
  await page.getByRole("button", { name: /Column stats/ }).click();
  await page.waitForFunction(() => /Mean/.test(document.querySelector("#stats-dialog-body").textContent), null, { timeout: 8000 });
  const statsText = await page.locator("#stats-dialog-body").innerText();
  if (/unavailable|Binder/i.test(statsText)) throw new Error(`calc column stats failed: ${statsText}`);
  await page.click("#stats-close-btn");
  console.log("Calculated column stats verified");

  // 1c4. Unitless columns never auto-invent a currency unit; explicit user formats apply & persist
  const firstMoney = await page.locator('.vgrid-cell[data-r="0"][data-c="2"]').innerText();
  if (/[$€£¥]|USD/.test(firstMoney)) throw new Error(`unitless Money Amount must not invent currency, got ${firstMoney}`);
  await page.locator(".vgrid-hcell", { hasText: "Money Amount" }).click();
  await page.selectOption("#col-fmt-kind", "currency");
  await page.click("#col-fmt-apply");
  await page.waitForFunction(() => /[$€£]\s?100\.00/.test(document.querySelector('.vgrid-cell[data-r="0"][data-c="2"]').textContent.trim()), null, { timeout: 5000 });
  await page.locator(".vgrid-hcell", { hasText: "Money Amount" }).click();
  await page.selectOption("#col-fmt-kind", "number");
  await page.fill("#col-fmt-decimals", "1");
  await page.click("#col-fmt-apply");
  await page.waitForFunction(() => document.querySelector('.vgrid-cell[data-r="0"][data-c="2"]').textContent.trim() === "100.0", null, { timeout: 5000 });
  if (!fs.readFileSync(path.join(tmpDir, "project.yaml"), "utf8").includes("formats")) throw new Error("format not persisted in project.yaml");
  console.log("Column display formats verified");

  // 1d. Keyboard navigation in the grid (roving tabindex, arrows, Enter)
  await page.locator('.vgrid-cell[data-r="0"][data-c="0"]').focus();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowRight");
  const focused = await page.evaluate(() => {
    const e = document.activeElement;
    return e && e.dataset ? `${e.dataset.r},${e.dataset.c}` : null;
  });
  if (focused !== "1,1") throw new Error(`arrow navigation expected 1,1 got ${focused}`);
  await page.keyboard.press("Enter");
  const fb = await page.inputValue("#formula-input");
  if (fb !== "NO") throw new Error(`Enter should show cell value NO in formula bar, got ${fb}`);
  console.log("Grid keyboard navigation verified");
  // long values: real ellipsis on the text, full value in the tooltip
  const ell = await page.evaluate(() => {
    const cell = document.querySelector('.vgrid-cell[data-r="0"][data-c="0"]');
    const w = cell.style.width;
    cell.style.width = "28px";
    const span = cell.querySelector(".vgrid-text");
    const r = { overflow: getComputedStyle(span).textOverflow, clipped: span.scrollWidth > span.clientWidth, title: cell.title, text: span.textContent };
    cell.style.width = w;
    return r;
  });
  if (ell.overflow !== "ellipsis" || !ell.clipped || ell.title !== ell.text || !ell.title) throw new Error(`grid cell must ellipsize with a full-value tooltip: ${JSON.stringify(ell)}`);
  await page.fill("#formula-input", "=[@[Money Amount]]*2");
  await page.click("#formula-run-btn");
  await page.waitForSelector("#formula-preview-rows:not([hidden])", { timeout: 5000 });
  await page.screenshot({ path: path.join(screenshotsDir, "01-table-sheet.png") });

  // 2. Notebook tab: run first SQL cell
  await page.click("#tab-notebook");
  await page.waitForSelector(".nb-cell", { timeout: 5000 });
  await page.locator(".nb-cell").first().getByRole("button", { name: "Run" }).click();
  await page.waitForSelector(".nb-output .mini-table", { timeout: 10000 });
  await page.screenshot({ path: path.join(screenshotsDir, "02-notebook.png") });
  for (const label of ["Move cell up", "Move cell down", "Delete cell"]) {
    if ((await page.getByRole("button", { name: label }).count()) < 1) throw new Error(`missing button ${label}`);
  }
  console.log("Notebook SQL cell + button labels verified");

  // 2b. Python notebook cell: reads the active table, prints, returns a value and an output grid
  if (havePython) {
    await page.click("#nb-add-python");
    const cell = page.locator(".nb-cell").last();
    await cell.locator("select").selectOption("python");
    await cell.locator("textarea.nb-editor").fill(
      "df = kalq.tables['Sales']\nprint(len(df), 'rows')\nkalq.result(float(df['Money Amount'].sum()))\nkalq.output('top', df.nlargest(2, 'Money Amount'))"
    );
    await cell.getByRole("button", { name: "Run" }).click();
    await cell.locator(".nb-stdout").waitFor({ timeout: 30000 });
    const text = await cell.locator(".nb-output").innerText();
    if (!text.includes("5 rows") || !text.includes("630") || !text.includes("East")) {
      throw new Error(`unexpected Python cell output: ${text}`);
    }
    await page.screenshot({ path: path.join(screenshotsDir, "02b-notebook-python.png") });
    console.log("Notebook Python cell verified");
  } else {
    console.log("Skipping Python notebook cell (example-projects/.venv/bin/python not present)");
  }

  // 3. Chart Builder tab: build a bar chart & save
  await page.click("#tab-charts");
  await page.waitForSelector(".field-pill", { timeout: 5000 });
  await setMark(page, "bar");
  await page.selectOption('.shelf-select[data-channel="x"]', "Region");
  await page.selectOption('.shelf-select[data-channel="y"]', "Money Amount");
  await page.selectOption("#cb-y-agg", "sum");
  await page.fill("#cb-title-input", "Revenue by Region");
  // invalid name: inline hint, Save disabled; suggestion fixes it
  await page.fill("#cb-save-name", "Revenue by Region");
  await page.waitForSelector("#cb-save-hint button", { timeout: 3000 });
  if (!(await page.locator("#cb-save-btn").isDisabled())) throw new Error("Save should be disabled for an invalid name");
  if (!(await page.locator("#cb-save-hint").innerText()).includes("no spaces")) throw new Error("missing inline name hint");
  await page.fill("#cb-save-name", "revenue_by_region");
  if (await page.locator("#cb-save-btn").isDisabled()) throw new Error("Save should be enabled for a valid name");
  await page.waitForFunction(
    () => document.querySelector("#cb-chart-canvas canvas") !== null,
    { timeout: 10000 }
  );
  await page.click("#cb-save-btn");
  await page.waitForSelector("#chart-list .nav-item", { timeout: 5000 });
  await page.waitForTimeout(350);
  await page.screenshot({ path: path.join(screenshotsDir, "03-chart-builder.png") });
  console.log("Chart Builder bar chart verified & saved");

  // 4. Dashboard tab: verify saved chart renders
  await page.click("#tab-dashboard");
  await page.waitForSelector(".dash-card .dash-chart canvas", { timeout: 10000 });
  await page.waitForTimeout(350);
  await page.screenshot({ path: path.join(screenshotsDir, "04-dashboard.png") });
  console.log("Dashboard verified");
  // one title per card (header only), legend/axis titles separated, nothing clipped at the right edge
  const cardOpt = await page.evaluate(() => {
    const o = window.echarts.getInstanceByDom(document.querySelector(".dash-card .dash-chart")).getOption();
    return {
      titles: (o.title || []).map((t) => t.text).filter(Boolean),
      containLabel: o.grid[0].containLabel,
      xLoc: o.xAxis[0].nameLocation,
      top: o.grid[0].top,
      right: o.grid[0].right,
    };
  });
  if (cardOpt.titles.length) throw new Error(`card repeats the chart title inside the chart: ${cardOpt.titles}`);
  if (!cardOpt.containLabel || cardOpt.xLoc !== "middle" || cardOpt.top < 40 || cardOpt.right < 32) throw new Error(`card layout not polished: ${JSON.stringify(cardOpt)}`);
  if ((await page.locator(".dash-card-title").first().innerText()).trim() !== "Revenue by Region") throw new Error("card header title missing");
  const polished = await page.evaluate(async () => {
    const { polishOption } = await import("/js/chart-fix.js");
    const raw = { title: { text: "T", subtext: "S" }, legend: { type: "scroll", data: ["a"], top: 54 }, toolbox: { feature: { a: {}, b: {} } }, grid: { top: 60, right: "5%", bottom: 44 }, xAxis: { name: "Order Date", type: "category", data: ["a"] }, yAxis: { name: "Money Amount" } };
    const o = polishOption(raw, {});
    const c = polishOption(raw, { card: true });
    return { o, c, rawTop: raw.grid.top, rawLoc: raw.xAxis.nameLocation };
  });
  if (polished.rawTop !== 60 || polished.rawLoc !== undefined) throw new Error("polishOption must not mutate its input");
  if (!(polished.o.legend.top >= 36 && polished.o.grid.top >= polished.o.legend.top + 28 + 8)) throw new Error(`title/legend/y-axis-title rows overlap: ${JSON.stringify(polished.o)}`);
  if (polished.o.xAxis.nameLocation !== "middle" || polished.o.grid.right < 32 || polished.o.grid.bottom < 60) throw new Error("x-axis title not protected from clipping");
  if (polished.c.title.text !== "S" || polished.c.title.subtext) throw new Error("card option should drop the title but keep the subtitle as one small line");
  if (!(polished.c.legend.right >= 80 && polished.c.legend.left === 0)) throw new Error("legend must stay clear of the toolbox");
  console.log("Dashboard single title and chart layout polish verified");


  // ------------------------------------------------------------------ design-system / UX (Studio polish)
  const metaScheme = () => page.evaluate(() => document.querySelector('meta[name="color-scheme"]').content);
  const shot = async (name) => {
    await page.waitForTimeout(350); // let transitions settle
    await page.screenshot({ path: path.join(screenshotsDir, name) });
  };

  // U1. Dashboard cards show the chart's display title, not the technical save name
  const cardTitle = (await page.locator(".dash-card-title").first().innerText()).trim();
  if (cardTitle !== "Revenue by Region") throw new Error(`dashboard card should show the display title, got "${cardTitle}"`);
  console.log("Dashboard display title verified");

  // U2. Formula suggestions come from the table's real columns and run without error
  await page.click("#tab-table");
  await page.waitForSelector("#formula-suggest .suggest-chip", { timeout: 5000 });
  const ph = await page.getAttribute("#formula-input", "placeholder");
  if (!ph.includes('SUMIFS(Sales[Money Amount], Sales[Region], "North")')) throw new Error(`placeholder not schema-aware: ${ph}`);
  const chipCount = await page.locator("#formula-suggest .suggest-chip").count();
  if (chipCount < 3) throw new Error(`expected >=3 formula suggestions, got ${chipCount}`);
  for (let i = 0; i < chipCount; i++) {
    await page.locator("#formula-suggest .suggest-chip").nth(i).click();
    await page.waitForFunction(
      (n) => !document.querySelector("#formula-result-bar").hidden && document.querySelector("#formula-value-out").textContent.length > 0,
      i,
      { timeout: 8000 }
    );
    const badge = (await page.locator("#formula-grain-badge").innerText()).trim();
    if (badge === "Error") throw new Error(`suggested formula ${i} errored: ${await page.locator("#formula-value-out").innerText()}`);
  }
  await page.locator("#formula-suggest .suggest-chip").first().click();
  await page.waitForFunction(() => document.querySelector("#formula-value-out").textContent.trim() === "100", null, { timeout: 5000 });
  console.log("Formula suggestions verified");

  // U3. Command palette: Ctrl+K, fuzzy search, actions
  await page.locator("body").click({ position: { x: 4, y: 4 } });
  await page.keyboard.press("Control+k");
  await page.waitForSelector("dialog.palette[open]", { timeout: 3000 });
  await page.keyboard.type("gonb");
  if (!(await page.locator(".palette-item").first().innerText()).includes("Go to Notebook")) throw new Error("fuzzy search 'gonb' should surface Go to Notebook");
  await page.keyboard.press("Enter");
  await page.waitForSelector("#panel-notebook:not([hidden])", { timeout: 3000 });
  await page.keyboard.press("Control+k");
  await page.waitForSelector("dialog.palette[open]");
  await page.keyboard.type("go to table Sales");
  await page.keyboard.press("Enter");
  await page.waitForSelector("#panel-table:not([hidden])", { timeout: 3000 });
  await page.keyboard.press("Control+k");
  await page.waitForSelector("dialog.palette[open]");
  const paletteLabels = await page.locator(".palette-item .palette-label").allTextContents();
  for (const want of ["Import data", "New chart", "New notebook cell: SQL", "Export table as CSV", "Toggle light or dark theme", "Help: keyboard shortcuts"]) {
    if (!paletteLabels.some((l) => l.includes(want))) throw new Error(`palette missing action "${want}"; have ${paletteLabels}`);
  }
  await shot("06-command-palette.png");
  await page.keyboard.type("theme");
  await page.keyboard.press("Enter");
  await page.waitForFunction(() => document.querySelector('meta[name="color-scheme"]').content === "dark", null, { timeout: 3000 });
  console.log("Command palette verified");

  // U4. Dark-mode screenshots and a computed WCAG AA contrast audit for small text
  async function contrastAudit(label) {
    await page.waitForTimeout(350); // let colour transitions settle
    const fails = await page.evaluate(() => {
      const parse = (c) => {
        const m = c.match(/rgba?\(([^)]+)\)/);
        if (m) {
          const p = m[1].split(/[ ,\/]+/).filter(Boolean).map(Number);
          return { r: p[0], g: p[1], b: p[2], a: p[3] === undefined ? 1 : p[3] };
        }
        const l = c.match(/color\(srgb ([^)]+)\)/);
        if (l) {
          const p = l[1].split(/[ \/]+/).filter(Boolean).map(Number);
          return { r: p[0] * 255, g: p[1] * 255, b: p[2] * 255, a: p[3] === undefined ? 1 : p[3] };
        }
        return null;
      };
      const over = (top, bottom) => {
        const a = top.a + bottom.a * (1 - top.a);
        const mix = (t, b) => (t * top.a + b * bottom.a * (1 - top.a)) / (a || 1);
        return { r: mix(top.r, bottom.r), g: mix(top.g, bottom.g), b: mix(top.b, bottom.b), a };
      };
      const lum = ({ r, g, b }) => {
        const f = (v) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
        return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
      };
      const bgOf = (el) => {
        const layers = [];
        for (let e = el; e; e = e.parentElement) {
          const c = parse(getComputedStyle(e).backgroundColor);
          if (c && c.a > 0) layers.push(c);
          if (c && c.a === 1) break;
        }
        let acc = { r: 255, g: 255, b: 255, a: 1 };
        const root = parse(getComputedStyle(document.documentElement).backgroundColor);
        if (root && root.a > 0) acc = root;
        for (const l of layers.reverse()) acc = over(l, acc);
        return acc;
      };
      const out = [];
      const sel = ".nav-meta, .type-tag, .brand-sub, .section-header h2, .badge, .pager-text, .muted, .vgrid-cell.rownum, .field-label, .suggest-label, .nav-empty, .drop-hint, .dash-card-sub";
      for (const el of document.querySelectorAll(sel)) {
        if (!el.offsetParent || !el.textContent.trim()) continue;
        const cs = getComputedStyle(el);
        const fg = parse(cs.color);
        const ratio = (() => {
          const bg = bgOf(el);
          const f = over(fg, bg);
          const [a, b] = [lum(f), lum(bg)].sort((x, y) => y - x);
          return (a + 0.05) / (b + 0.05);
        })();
        const px = parseFloat(cs.fontSize);
        if (ratio < 4.5 || px < 11) out.push(`${el.className || el.tagName} "${el.textContent.trim().slice(0, 20)}" ratio=${ratio.toFixed(2)} size=${px}`);
      }
      return out;
    });
    if (fails.length) throw new Error(`${label} contrast/size failures:\n${fails.join("\n")}`);
  }
  await contrastAudit("dark/table");
  await shot("07-table-dark.png");
  await page.click("#tab-notebook");
  await page.waitForSelector(".nb-cell");
  await shot("07-notebook-dark.png");
  await page.click("#tab-charts");
  await page.waitForTimeout(400);
  await shot("07-chart-builder-dark.png");
  await page.click("#tab-dashboard");
  await page.waitForSelector(".dash-card .dash-chart canvas", { timeout: 10000 });
  await page.waitForTimeout(400);
  await contrastAudit("dark/dashboard");
  await shot("07-dashboard-dark.png");
  await page.click("#theme-toggle");
  await page.waitForFunction(() => document.querySelector('meta[name="color-scheme"]').content !== "dark", null, { timeout: 3000 });
  await page.click("#tab-table");
  await contrastAudit("light/table");
  console.log("Dark screenshots + AA contrast audit verified");

  // U5. `?` opens the shortcuts overlay (not while typing), Escape closes it
  await page.locator("body").click({ position: { x: 4, y: 4 } });
  await page.keyboard.press("?");
  await page.waitForSelector("dialog.help-dialog[open]", { timeout: 3000 });
  const helpText = await page.locator("dialog.help-dialog").innerText();
  if (!/command palette/i.test(helpText) || !/Undo/.test(helpText)) throw new Error("help overlay lacks shortcuts");
  await shot("08-shortcuts.png");
  await page.keyboard.press("Escape");
  await page.waitForSelector("dialog.help-dialog", { state: "detached", timeout: 3000 });
  await page.focus("#formula-input");
  await page.keyboard.type("?");
  if ((await page.locator("dialog.help-dialog").count()) !== 0) throw new Error("? must not open help while typing in an input");
  await page.fill("#formula-input", "");
  console.log("Shortcuts overlay verified");

  // U6. Undo for destructive actions (chart, calculated column, notebook cell)
  const chartYaml = path.join(tmpDir, "charts/revenue_by_region.yaml");
  // deleting asks first; Cancel keeps the chart
  await page.locator('[aria-label="Delete chart revenue_by_region"]').click();
  const confirmDlg = page.getByRole("dialog").filter({ has: page.getByRole("heading", { name: /Delete chart/ }) });
  await confirmDlg.waitFor({ timeout: 3000 });
  await confirmDlg.getByRole("button", { name: "Cancel", exact: true }).click();
  await page.waitForTimeout(300);
  if (!fs.existsSync(chartYaml)) throw new Error("Cancel must keep the chart");
  const confirmDelete = async () => page.getByRole("dialog").getByRole("button", { name: "Delete chart", exact: true }).click();
  await page.locator('[aria-label="Delete chart revenue_by_region"]').click();
  await confirmDelete();
  await page.waitForSelector(".toast.undo", { timeout: 3000 });
  await page.waitForFunction(() => document.querySelectorAll("#chart-list .nav-item").length === 0, null, { timeout: 5000 });
  if (fs.existsSync(chartYaml)) throw new Error("chart file should be gone after delete");
  await shot("09-undo-toast.png");
  await page.locator(".toast.undo:not(.leaving) .toast-action").click();
  await page.waitForFunction(() => document.querySelectorAll("#chart-list .nav-item").length === 1, null, { timeout: 5000 });
  if (!fs.existsSync(chartYaml)) throw new Error("chart file should be back after undo");
  // Ctrl/Cmd+Z also undoes
  await page.locator('[aria-label="Delete chart revenue_by_region"]').click();
  await confirmDelete();
  await page.waitForSelector(".toast.undo");
  await page.waitForFunction(() => document.querySelectorAll("#chart-list .nav-item").length === 0, null, { timeout: 5000 });
  await page.locator("body").click({ position: { x: 4, y: 4 } });
  await page.keyboard.press("Control+z");
  await page.waitForFunction(() => document.querySelectorAll("#chart-list .nav-item").length === 1, null, { timeout: 5000 });
  console.log("Chart delete + undo verified");

  await page.locator(".vgrid-hcell", { hasText: "Net Amount" }).click();
  await page.locator("#col-remove-calc").click();
  await page.waitForFunction(() => ![...document.querySelectorAll(".vgrid-hcell-name")].some((e) => e.textContent === "Net Amount"), null, { timeout: 8000 });
  await page.locator(".toast.undo:not(.leaving) .toast-action").click();
  await page.waitForFunction(() => [...document.querySelectorAll(".vgrid-hcell-name")].some((e) => e.textContent === "Net Amount"), null, { timeout: 8000 });
  console.log("Calculated column remove + undo verified");

  await page.click("#tab-notebook");
  const cellsBefore = await page.locator(".nb-cell").count();
  await page.locator(".nb-cell").last().getByRole("button", { name: "Delete cell" }).click();
  if ((await page.locator(".nb-cell").count()) !== cellsBefore - 1) throw new Error("cell should be removed");
  await page.locator(".toast.undo:not(.leaving) .toast-action").click();
  await page.waitForFunction((n) => document.querySelectorAll(".nb-cell").length === n, cellsBefore, { timeout: 3000 });
  console.log("Notebook cell remove + undo verified");
  await page.click("#tab-table");
  noErrorsEarly();
  // ------------------------------------------------------------------ regressions
  const noErrors = (step) => {
    if (consoleErrors.length) throw new Error(`JS errors during ${step}: ${consoleErrors.join("; ")}`);
  };
  const geos = ["AA", "BB", "CC", "DD"];
  const lifeRows = ["geo,year,sex,e0,e65"];
  for (const g of geos) for (const y of [2000, 2001, 2002]) for (const sx of ["F", "M"]) {
    lifeRows.push(`${g},${y},${sx},${70 + y - 2000 + (sx === "F" ? 5 : 0)},${15 + y - 2000}`);
  }
  const lifeCsv = path.join(tmpDir, "life.csv");
  const otherCsv = path.join(tmpDir, "other.csv");
  fs.writeFileSync(lifeCsv, lifeRows.join("\n") + "\n");
  fs.writeFileSync(otherCsv, "k,v\na,1\nb,2\n");

  // G1. Multi-file import picker
  if ((await page.locator("#file-input").getAttribute("multiple")) === null) throw new Error("file input must accept multiple files");
  await page.setInputFiles("#file-input", [lifeCsv, otherCsv]);
  await page.waitForFunction(() => document.querySelectorAll("#table-list .nav-name").length === 3, null, { timeout: 15000 });
  await page.waitForTimeout(1200); // let the import finish switching back to the Table tab
  console.log("Multi-file import verified");

  // G2. Notebook: aggregate query keeps the notebook visible; changing language runs as SQL
  await page.click("#tab-notebook");
  await page.waitForSelector(".nb-cell");
  await page.click("#nb-add-sql");
  const agg = page.locator(".nb-cell").last();
  await agg.locator("textarea.nb-editor").fill('SELECT year, sex, avg(e0) AS avg_e0, count(*) AS n FROM "life" GROUP BY year, sex ORDER BY 1, 2');
  await agg.getByRole("button", { name: "Run" }).click();
  await agg.locator(".nb-output .mini-table").waitFor({ timeout: 10000 });
  await page.waitForTimeout(500);
  if ((await page.locator(".nb-cell").count()) < 3) throw new Error("notebook blanked after aggregate query");
  noErrors("notebook aggregate");
  await page.click("#nb-add-formula");
  const sw = page.locator(".nb-cell").last();
  await sw.locator("textarea.nb-editor").fill('SELECT geo, sum(e0) AS s FROM "life" GROUP BY geo');
  await sw.locator("select").selectOption("sql");
  await sw.getByRole("button", { name: "Run" }).click();
  await sw.locator(".nb-output .mini-table").waitFor({ timeout: 10000 });
  console.log("Notebook aggregate + language switch verified");
  // Run All shows per-cell + global state
  await page.click("#nb-run-all");
  await page.waitForSelector("#nb-run-status:has-text('Finished')", { timeout: 20000 });
  if ((await page.locator(".nb-cell[data-state='done'], .nb-cell[data-state='error']").count()) < 3) throw new Error("cells lack finished state");
  console.log("Run All state verified");
  noErrors("run all");

  // G3. Chart builder: select axes (no blank), friendly errors, time shelf validation, a11y table
  await page.click("#tab-charts");
  await page.selectOption("#cb-table-select", "life");
  await page.waitForSelector('.shelf-select[data-channel="x"] option[value="geo"]', { state: "attached" });
  await setMark(page, "bar");
  await page.selectOption('.shelf-select[data-channel="x"]', "geo");
  await page.selectOption('.shelf-select[data-channel="y"]', "e0");
  await page.selectOption('.shelf-select[data-channel="color"]', "sex");
  await page.waitForSelector("#cb-chart-canvas canvas", { timeout: 10000 });
  await page.waitForTimeout(500);
  if (!(await page.locator('.shelf-select[data-channel="x"]').isVisible())) throw new Error("chart builder blanked");
  noErrors("chart builder axes");
  const a11y = page.locator("#cb-chart-data details table");
  if ((await a11y.count()) !== 1) throw new Error("missing accessible chart data table");
  if (!(await a11y.textContent()).includes("AA")) throw new Error("a11y table lacks values");
  if (!(await page.locator("#cb-chart-canvas").getAttribute("aria-description"))) throw new Error("missing aria-description");
  // text Y with sum: friendly error
  await page.selectOption('.shelf-select[data-channel="y"]', "sex");
  await page.selectOption("#cb-y-agg", "sum");
  await page.waitForFunction(() => /Error|can't|cannot|not numeric/i.test(document.querySelector("#cb-preview-status").textContent), null, { timeout: 8000 });
  const st = await page.locator("#cb-preview-status").innerText();
  if (/Binder|sum\(|VARCHAR/i.test(st) || !/count/i.test(st)) throw new Error(`unfriendly text-Y error: ${st}`);
  await page.selectOption('.shelf-select[data-channel="y"]', "e0");
  // time shelf: text field rejected with a warning; year accepted
  await page.selectOption('.shelf-select[data-channel="time"]', "geo");
  await page.waitForSelector("#cb-time-warning:not([hidden])", { timeout: 3000 });
  await page.selectOption('.shelf-select[data-channel="time"]', "year");
  await page.waitForSelector("#cb-time-warning[hidden]", { state: "attached", timeout: 3000 });
  // animated chart exposes playback controls
  await setMark(page, "bar_race");
  await page.waitForFunction(() => /Bar race/.test(document.querySelector("#cb-preview-status").textContent), null, { timeout: 8000 });
  await page.waitForSelector("#cb-anim-controls:not([hidden])", { timeout: 5000 });
  await page.waitForSelector("#cb-anim-label", { timeout: 2000 });
  // exactly one playback bar: ECharts' own timeline is hidden while ours drives it
  const tlVisible = await page.evaluate(() => (window.echarts.getInstanceByDom(document.getElementById("cb-chart-canvas")).getOption().timeline || []).some((t) => t.show !== false));
  if (tlVisible) throw new Error("ECharts timeline bar must be hidden (duplicate playback controls)");
  if ((await page.locator("#cb-anim-play").getAttribute("aria-pressed")) === "true") await page.click("#cb-anim-play");
  await page.waitForFunction(() => document.querySelector("#cb-anim-play").textContent.trim() === "Play");
  const parked = await page.locator("#cb-anim-label").innerText();
  await page.waitForTimeout(2500);
  if ((await page.locator("#cb-anim-label").innerText()) !== parked) throw new Error("paused animation must not advance");
  await page.click("#cb-anim-play");
  await page.waitForFunction((b) => document.querySelector("#cb-anim-label").textContent !== b, parked, { timeout: 9000 });
  await page.click("#cb-anim-play");
  const before = await page.locator("#cb-anim-label").innerText();
  await page.click("#cb-anim-next");
  await page.waitForFunction((b) => document.querySelector("#cb-anim-label").textContent !== b, before, { timeout: 3000 });
  await page.fill("#cb-title-input", "Life");
  await page.screenshot({ path: path.join(screenshotsDir, "05-chart-animation.png") });
  noErrors("time shelf / animation");
  console.log("Chart builder: axes, friendly error, time shelf, animation controls, a11y verified");

  // G4. Saved chart restores its own table
  await page.selectOption('.shelf-select[data-channel="time"]', "");
  await setMark(page, "bar");
  await page.fill("#cb-save-name", "life_chart");
  await page.click("#cb-save-btn");
  await page.waitForFunction(() => [...document.querySelectorAll("#chart-list .nav-name")].some((e) => e.textContent.includes("life_chart")), null, { timeout: 5000 });
  await page.selectOption("#cb-table-select", "Sales");
  await page.locator("#chart-list .nav-item", { hasText: "revenue_by_region" }).click();
  await page.waitForFunction(() => document.querySelector("#cb-table-select").value === "Sales", null, { timeout: 5000 });
  await page.selectOption("#cb-table-select", "life");
  await page.locator("#chart-list .nav-item", { hasText: "revenue_by_region" }).click();
  await page.waitForFunction(() => document.querySelector("#cb-table-select").value === "Sales", null, { timeout: 5000 });
  await page.waitForFunction(() => /5 row/.test(document.querySelector("#cb-preview-status").textContent), null, { timeout: 5000 });
  if ((await page.inputValue('.shelf-select[data-channel="x"]')) !== "Region") throw new Error("saved chart x not restored");
  console.log("Saved chart table restore verified");
  noErrors("saved chart restore");


  // ------------------------------------------------------------------ chart studio round
  // import a quakes-like CSV (ISO ...Z timestamps) through the upload endpoint
  const quakesCsv = fs.readFileSync(path.join(__dirname, "fixtures-quakes.csv"), "utf8");
  await page.evaluate(async (csv) => {
    const fd = new FormData();
    fd.append("file", new Blob([csv], { type: "text/csv" }), "quakes.csv");
    const r = await fetch("/api/import", { method: "POST", headers: { "x-kalq-token": sessionStorage.getItem("kalq-studio-token") }, body: fd });
    if (!r.ok) throw new Error("quakes import failed");
  }, quakesCsv);
  await page.reload({ waitUntil: "networkidle" });
  await page.click("#tab-charts");
  await page.selectOption("#cb-table-select", "quakes");
  await page.waitForSelector('.shelf-select[data-channel="x"] option[value="mag"]', { state: "attached" });
  // switching to a raw-point mark resets the Y aggregate to none; switching back restores sum
  await setMark(page, "bar");
  await page.selectOption('.shelf-select[data-channel="y"]', "depth");
  if ((await page.inputValue("#cb-y-agg")) !== "sum") throw new Error("bar Y should default to sum");
  for (const raw of ["scatter", "bubble", "scatter3d", "parallel", "scatter_matrix"]) {
    await setMark(page, raw);
    if (raw === "parallel" || raw === "scatter_matrix") {
      // these read Dimensions, not Y: the Y well is not shown at all
      if ((await page.locator('.shelf[data-channel="y"]').count()) !== 0) throw new Error(`${raw} must not show a Y well`);
      if ((await page.locator('.shelf[data-channel="tooltip"] .well-label').innerText()) !== "Dimensions") throw new Error(`${raw} needs a Dimensions well`);
    } else if ((await page.inputValue("#cb-y-agg")) !== "none") throw new Error(`${raw} must reset Y aggregation to none`);
    await setMark(page, "bar");
    if ((await page.inputValue("#cb-y-agg")) !== "sum") throw new Error(`bar after ${raw} must default back to sum`);
  }
  await setMark(page, "scatter");
  await page.selectOption('.shelf-select[data-channel="y"]', "latitude");
  if ((await page.inputValue("#cb-y-agg")) !== "none") throw new Error("a new Y field on a scatter must stay raw");
  await setMark(page, "bar");
  await page.selectOption('.shelf-select[data-channel="y"]', "");
  // timestamp column is accepted on Time and defaults to a year bucket
  await setMark(page, "scatter");
  await page.selectOption('.shelf-select[data-channel="x"]', "longitude");
  await page.selectOption('.shelf-select[data-channel="y"]', "latitude");
  await page.selectOption("#cb-y-agg", "none");
  await page.selectOption('.shelf-select[data-channel="time"]', "time");
  await page.waitForSelector('.shelf[data-channel="time"] .cbx-unit', { timeout: 3000 });
  if ((await page.inputValue('.shelf[data-channel="time"] .cbx-unit')) !== "year") throw new Error("time unit should default to year");
  await page.waitForSelector("#cb-anim-controls:not([hidden])", { timeout: 8000 });
  await page.waitForFunction(() => /\d{4}/.test(document.querySelector("#cb-anim-label").textContent), null, { timeout: 5000 });
  // metadata disclosure
  const stat = await page.locator("#cb-preview-status").innerText();
  if (!/4 rows/.test(stat)) throw new Error(`meta disclosure missing: ${stat}`);
  // data table lists named fields, including the time field
  const heads = await page.locator("#cb-chart-data th").allTextContents();
  for (const f of ["longitude", "latitude", "time"]) if (!heads.includes(f)) throw new Error(`data table lacks ${f}: ${heads}`);
  // changing the mark stops the animation and hides the timeline
  await setMark(page, "bar");
  await page.waitForSelector("#cb-anim-controls", { state: "hidden", timeout: 3000 });
  await page.selectOption('.shelf-select[data-channel="time"]', "");
  // every channel is reachable
  await page.click("#cb-more-channels");
  for (const ch of ["shape", "opacity", "facet_row", "facet_col", "tooltip"]) {
    if ((await page.locator(`.shelf[data-channel="${ch}"] .shelf-select`).count()) !== 1) throw new Error(`channel ${ch} missing`);
  }
  // facet settings expose shared/independent scales and write facet_opts.shared_x / shared_y
  await page.selectOption('.shelf-select[data-channel="facet_row"]', "magType");
  await page.click('.shelf[data-channel="facet_row"] .cbx-gear');
  await page.waitForSelector('.kpop select[aria-label="X scale"]');
  const facetReq = page.waitForRequest((r) => r.method() === "POST" && r.url().endsWith("/api/chart") && /shared_y/.test(r.postData() || ""));
  await page.selectOption('.kpop select[aria-label="Y scale"]', "independent");
  const facetBody = JSON.parse((await facetReq).postData());
  if (facetBody.spec.facet_opts.shared_y !== false) throw new Error(`shared_y not written: ${JSON.stringify(facetBody.spec.facet_opts)}`);
  if (!/Y is independent/.test(await page.locator(".facet-scale-status").innerText())) throw new Error("facet panel must show the active scale mode");
  await page.keyboard.press("Escape");
  await page.selectOption('.shelf-select[data-channel="facet_row"]', "");
  await setMark(page, "scatter3d");
  if ((await page.locator('.shelf[data-channel="z"]').count()) !== 1) throw new Error("Z shelf missing for 3D");
  // 3D cannot export SVG (WebGL): disabled with an explanation, and a 3x PNG is offered instead
  await page.click("#cb-export-btn");
  const svgItem = page.locator('.kpop [data-export="svg"]');
  if ((await svgItem.getAttribute("aria-disabled")) !== "true" || !/3D/.test((await svgItem.getAttribute("title")) || "")) throw new Error("3D SVG export must be disabled with an explanatory tooltip");
  if ((await page.locator('.kpop [data-export="png3x"]').count()) !== 1) throw new Error("3D export must offer a high-resolution PNG");
  await page.keyboard.press("Escape");
  await setMark(page, "bar");
  // whole-number calculated/derived columns are accepted on Time (probe), fractional ones are not
  await page.selectOption('.shelf-select[data-channel="time"]', "mag");
  await page.waitForSelector("#cb-time-warning:not([hidden])", { timeout: 3000 });
  await page.selectOption('.shelf-select[data-channel="time"]', "depth");
  await page.waitForSelector("#cb-time-warning[hidden]", { state: "attached", timeout: 5000 });
  await page.selectOption('.shelf-select[data-channel="time"]', "");
  // Format + Story tabs of the Visualize pane, then the export popover
  await page.click("#cb-tab-format");
  await page.fill('#cb-tabpanel-format input[aria-label="Opacity"]', "0.5");
  await page.click("#cb-tab-story");
  await page.fill('#cb-tabpanel-story input[aria-label="Subtitle"]', "A subtitle");
  await page.fill('#cb-tabpanel-story input[aria-label="Source note"]', "USGS sample");
  await page.selectOption('#cb-tabpanel-story select[aria-label="Annotation type"]', "yline");
  await page.fill('#cb-tabpanel-story input[aria-label="y value"]', "5");
  await page.fill('#cb-tabpanel-story input[aria-label="label"]', "target");
  await page.click("#cb-tabpanel-story .anno-form .btn-secondary");
  if (!/yline/.test(await page.locator("#cb-tabpanel-story .anno-list").innerText())) throw new Error("annotation not listed in the Story tab");
  // arrow keys move between the Visualize tabs
  await page.focus("#cb-tab-story");
  await page.keyboard.press("ArrowRight");
  if ((await page.getAttribute("#cb-tab-build", "aria-selected")) !== "true") throw new Error("tab keyboard navigation broken");
  await page.waitForTimeout(400);
  await page.click("#cb-export-btn");
  const [dl] = await Promise.all([page.waitForEvent("download"), page.click('.kpop [data-export="html"]')]);
  if (!/\.html$/.test(dl.suggestedFilename())) throw new Error("html export filename");
  await page.click("#cb-export-btn");
  const [png] = await Promise.all([page.waitForEvent("download"), page.click('.kpop [data-export="png"]')]);
  if (!/\.png$/.test(png.suggestedFilename())) throw new Error("png export filename");
  await page.click("#cb-export-btn");
  const [svg] = await Promise.all([page.waitForEvent("download"), page.click('.kpop [data-export="svg"]')]);
  if (!/\.svg$/.test(svg.suggestedFilename())) throw new Error("svg export filename");
  await page.screenshot({ path: path.join(screenshotsDir, "06-chart-studio.png") });
  // colour scale + top-N live behind the Color settings popover
  await page.selectOption('.shelf-select[data-channel="color"]', "place");
  await page.click('.shelf[data-channel="color"] .cbx-gear');
  await page.fill('.kpop input[aria-label="Top N"]', "2");
  await page.keyboard.press("Escape");
  // custom ECharts mode: live JSON errors, then a valid option renders
  await setMark(page, "custom");
  await page.fill("#cb-custom-editor", '{"series": [');
  await page.waitForSelector("#cb-custom-error:not([hidden])", { timeout: 3000 });
  await page.fill("#cb-custom-editor", '{"xAxis":{"type":"category"},"yAxis":{},"series":[{"type":"bar"}]}');
  await page.waitForSelector("#cb-custom-error", { state: "hidden", timeout: 3000 });
  await page.waitForSelector("#cb-chart-canvas canvas", { timeout: 8000 });
  await page.screenshot({ path: path.join(screenshotsDir, "07-chart-custom.png") });
  // clear stops everything
  await page.click("#cb-clear-btn");
  await page.waitForSelector("#cb-anim-controls", { state: "hidden" });


  // Typed wells: drag-to-well with compatibility feedback, maps, saved-map round trip, custom visuals
  const geoCsv = ["country,city,lat,lon,revenue,order_date", "France,Paris,48.86,2.35,120,2024-01-05", "Japan,Tokyo,35.68,139.69,340,2024-02-11", "Brazil,Sao Paulo,-23.55,-46.63,90,2024-03-20", "Australia,Sydney,-33.87,151.21,210,2024-04-02", "Atlantis,Lost City,10.0,-30.0,15,2024-05-15"].join("\n") + "\n";
  await page.evaluate(async (csv) => {
    const fd = new FormData();
    fd.append("file", new Blob([csv], { type: "text/csv" }), "geo_sales.csv");
    const r = await fetch("/api/import", { method: "POST", headers: { "x-kalq-token": sessionStorage.getItem("kalq-studio-token") }, body: fd });
    if (!r.ok) throw new Error("geo_sales import failed");
  }, geoCsv);
  await page.reload({ waitUntil: "networkidle" });
  await page.click("#tab-charts");
  await page.selectOption("#cb-table-select", "geo_sales");
  await page.waitForSelector('.field-pill[data-field="country"]');
  // fields are grouped by kind with a glyph
  const sectionOf = (f) => page.locator(`.field-pill[data-field="${f}"]`).evaluate((el) => el.closest(".cbx-fsec").dataset.section);
  for (const [f, sec] of [["revenue", "measures"], ["city", "dimensions"], ["order_date", "time"], ["country", "location"], ["lat", "location"], ["lon", "location"]]) {
    if ((await sectionOf(f)) !== sec) throw new Error(`${f} should be under ${sec}, got ${await sectionOf(f)}`);
  }
  await setMark(page, "bar");
  // drag a text field over the numeric Y well: it shows as incompatible and the drop is refused
  await page.locator('.field-pill[data-field="city"]').hover();
  await page.mouse.down();
  const yBox = await page.locator('.shelf[data-channel="y"]').boundingBox();
  await page.mouse.move(yBox.x + 30, yBox.y + 20, { steps: 6 });
  await page.mouse.move(yBox.x + 40, yBox.y + 24, { steps: 2 });
  const yCls = await page.getAttribute('.shelf[data-channel="y"]', "class");
  const xCls = await page.getAttribute('.shelf[data-channel="x"]', "class");
  await page.mouse.up();
  if (!/cannot-drop/.test(yCls) || !/can-drop/.test(xCls)) throw new Error(`drag feedback missing: y="${yCls}" x="${xCls}"`);
  if ((await page.inputValue('.shelf-select[data-channel="y"]')) !== "") throw new Error("an incompatible drop must be refused");
  await page.dragAndDrop('.field-pill[data-field="country"]', '.shelf[data-channel="x"]');
  await page.waitForFunction(() => document.querySelector('.shelf-select[data-channel="x"]').value === "country", null, { timeout: 3000 });
  await page.dragAndDrop('.field-pill[data-field="revenue"]', '.shelf[data-channel="y"]');
  await page.waitForFunction(() => document.querySelector('.shelf-select[data-channel="y"]').value === "revenue", null, { timeout: 3000 });
  await page.waitForSelector("#cb-chart-canvas canvas", { timeout: 8000 });
  // suggestions follow the placed fields: country + number offers a filled map
  await page.waitForSelector('#cb-suggest-strip .cbx-sug[data-mark="choropleth"]', { timeout: 3000 });
  // filled map: the country field moves from X into the Location well on its own
  const mapResp = page.waitForResponse((r) => r.url().endsWith("/api/chart") && r.request().method() === "POST");
  await page.click('#cb-suggest-strip .cbx-sug[data-mark="choropleth"]');
  if ((await page.inputValue('.shelf-select[data-channel="geo"]')) !== "country") throw new Error("choropleth Location well not filled");
  if ((await page.inputValue('.shelf-select[data-channel="color"]')) !== "revenue") throw new Error("choropleth Colour well not filled");
  const mapData = (await (await mapResp).json()).data;
  await page.waitForSelector("#cb-chart-canvas canvas", { timeout: 8000 });
  const mapType = await page.evaluate(() => window.echarts.getInstanceByDom(document.getElementById("cb-chart-canvas")).getOption().series[0].type);
  if (mapType !== "map") throw new Error(`choropleth should render an ECharts map series, got ${mapType}`);
  if (mapData?.meta?.unmatched_geo > 0) {
    await page.waitForSelector("#cb-geo-notice:not([hidden])", { timeout: 3000 });
    if (!/(wasn't|weren't) recognised/.test(await page.locator("#cb-geo-notice").innerText())) throw new Error("unmatched-location notice wording");
  } else console.log("Note: server did not report meta.unmatched_geo; notice not exercised");
  await page.screenshot({ path: path.join(screenshotsDir, "19-chart-map.png") });
  // saving and reopening keeps the map's wells
  await page.fill("#cb-save-name", "revenue_map");
  await page.click("#cb-save-btn");
  await page.waitForSelector('#chart-list .nav-item:has-text("revenue_map")', { timeout: 5000 });
  await setMark(page, "geo_scatter");
  await page.dblclick('.field-pill[data-field="lat"]');
  await page.dblclick('.field-pill[data-field="lon"]');
  await page.waitForFunction(() => document.querySelector('.shelf-select[data-channel="longitude"]')?.value === "lon", null, { timeout: 3000 });
  if ((await page.inputValue('.shelf-select[data-channel="latitude"]')) !== "lat") throw new Error("double-click should fill Latitude");
  await page.waitForFunction(() => {
    const inst = window.echarts.getInstanceByDom(document.getElementById("cb-chart-canvas"));
    return inst && (inst.getOption().series || []).some((s) => s.coordinateSystem === "geo");
  }, null, { timeout: 8000 });
  await page.locator('#chart-list .nav-item:has-text("revenue_map")').click();
  await page.waitForFunction(() => document.querySelector('.shelf-select[data-channel="geo"]')?.value === "country", null, { timeout: 8000 });
  if (!(await page.locator('.mark-opt[data-mark="choropleth"]').getAttribute("class")).includes("active")) throw new Error("reloaded map should select the Filled map tile");
  // custom visual types: gallery entries from /api/visuals, and the editor with a live preview
  const visuals = await page.evaluate(async () => {
    const { apiFetch } = await import("/js/api.js");
    try { return await apiFetch("/api/visuals"); } catch { return null; }
  });
  await page.click("#cb-new-visual");
  await page.waitForSelector("#cbx-ve[open]");
  await page.fill("#ve-label", "Revenue bars");
  if ((await page.inputValue("#ve-name")) !== "revenue_bars") throw new Error("name should follow the label");
  await page.waitForSelector("#ve-preview canvas", { timeout: 8000 });
  await page.fill("#ve-option", "{ broken");
  await page.waitForSelector("#ve-error:not([hidden])");
  if (!(await page.locator("#ve-save").isDisabled())) throw new Error("invalid template must disable Save");
  await page.fill("#ve-option", '{"xAxis":{"type":"category","name":"{{slot.category}}"},"yAxis":{},"series":[{"type":"bar","encode":{"x":"category","y":"value"}}]}');
  await page.waitForSelector("#ve-error", { state: "hidden" });
  await page.screenshot({ path: path.join(screenshotsDir, "19-visual-editor.png") });
  if (Array.isArray(visuals)) {
    await page.click("#ve-save");
    await page.waitForSelector('.mark-opt[data-visual="revenue_bars"].active', { timeout: 8000 });
    await page.selectOption('.shelf-select[data-channel="slot:category"]', "city");
    await page.selectOption('.shelf-select[data-channel="slot:value"]', "revenue");
    const vReq = page.waitForRequest((r) => r.url().endsWith("/api/chart") && /"visual":"revenue_bars"/.test(r.postData() || ""));
    const body = JSON.parse((await vReq).postData());
    if (body.spec.mark !== "custom" || body.spec.encodings.slots.value.field !== "revenue") throw new Error(`custom visual spec shape: ${JSON.stringify(body.spec)}`);
    await page.waitForSelector("#cb-chart-canvas canvas", { timeout: 8000 });
    const builtin = visuals.find((v) => v.builtin);
    if (builtin) {
      await page.click(`.mark-opt[data-visual="${builtin.name}"]`);
      if ((await page.locator("#cb-shelves .shelf").count()) !== (builtin.slots || []).length) throw new Error("built-in visual wells should mirror its slots");
    }
    await page.click('.mark-opt[data-visual="revenue_bars"]');
    await page.click("#cb-edit-visual");
    await page.waitForSelector("#cbx-ve[open]");
    await page.click("#ve-delete");
    await page.locator(".confirm-dialog").getByRole("button", { name: "Delete visual type" }).click();
    await page.waitForSelector('.mark-opt[data-visual="revenue_bars"]', { state: "detached", timeout: 5000 });
    console.log("Custom visual types: create, render, delete verified");
  } else {
    await page.click("#cbx-ve .modal-header button");
    console.log("Note: /api/visuals not available on this server; custom visual save/render skipped");
  }
  noErrors("typed wells / maps / custom visuals");
  console.log("Chart builder: drag-to-well, kind sections, suggestions, maps, visual editor verified");

  // notebook: Chart this / Save as view / kalq.chart
  await page.click("#tab-notebook");
  await page.click("#nb-add-sql");
  const q = page.locator(".nb-cell").last();
  await q.locator("textarea.nb-editor").fill("SELECT magType, COUNT(*) AS n FROM quakes GROUP BY 1");
  await q.getByRole("button", { name: "Run" }).click();
  await q.locator(".nb-output .mini-table").waitFor({ timeout: 10000 });
  await q.getByRole("button", { name: "Save as view" }).click();
  await q.locator('.nb-save-view input').fill("mag_counts");
  await q.getByRole("button", { name: "Save view" }).click();
  await q.locator(".nb-save-view").getByText(/Saved view/).waitFor({ timeout: 5000 });
  await q.getByRole("button", { name: "Chart this" }).click();
  await page.waitForSelector("#panel-charts:not([hidden])", { timeout: 3000 });
  await page.waitForFunction(() => /result/.test(document.querySelector("#cb-table-select").selectedOptions[0].textContent), null, { timeout: 5000 });
  await page.selectOption("#cb-table-select", "mag_counts");
  await page.waitForSelector('.shelf-select[data-channel="x"] option[value="magType"]', { state: "attached" });
  await page.click("#tab-notebook");
  if (havePython) {
    await page.click("#nb-add-js");
    const js = page.locator(".nb-cell").last();
    await js.locator("textarea.nb-editor").fill('kalq.chart({xAxis:{type:"category",data:["A","B"]},yAxis:{},series:[{type:"bar",data:[1,2]}]})');
    await js.getByRole("button", { name: "Run" }).click();
    await js.locator(".nb-custom-chart canvas").waitFor({ timeout: 10000 });
    // a bare ECharts option returned through kalq.result renders as a chart too
    await page.click("#nb-add-js");
    const js2 = page.locator(".nb-cell").last();
    await js2.locator("textarea.nb-editor").fill('kalq.result({xAxis:{type:"category",data:["A","B"]},yAxis:{},series:[{type:"bar",data:[2,5]}]})');
    await js2.getByRole("button", { name: "Run" }).click();
    await js2.locator(".nb-custom-chart canvas").waitFor({ timeout: 10000 });
  }
  noErrors("chart studio round");
  console.log("Chart studio: time units, channels, popovers, export, custom editor verified");

  if (consoleErrors.length > 0) {
    throw new Error(`Page errors detected: ${consoleErrors.join("; ")}`);
  }

  // ------------------------------------------------------------------ first run: empty project
  const emptyDir = fs.mkdtempSync(path.join(os.tmpdir(), "kalq-studio-empty-"));
  fs.writeFileSync(path.join(emptyDir, "project.yaml"), "name: Fresh\nversion: 1\n");
  const second = await startServer(emptyDir);
  try {
    const p2 = await browser.newPage({ viewport: { width: 1360, height: 860 } });
    const errs2 = [];
    p2.on("pageerror", (e) => errs2.push(e.message));
    await p2.goto(second.url, { waitUntil: "networkidle" });
    await p2.waitForSelector(".onboarding", { timeout: 10000 });
    if ((await p2.locator(".tour-card").count()) !== 4) throw new Error("tour should explain the 4 tabs");
    await p2.screenshot({ path: path.join(screenshotsDir, "10-onboarding.png") });
    await p2.click("#onboard-sample");
    await p2.waitForFunction(() => [...document.querySelectorAll("#table-list .nav-name")].some((e) => e.textContent === "sample_sales"), null, { timeout: 15000 });
    await p2.waitForSelector(".vgrid-row", { timeout: 10000 });
    const yearCell = (await p2.locator('.vgrid-cell[data-r="0"][data-c="0"]').innerText()).trim();
    if (yearCell !== "2020") throw new Error(`year should show without separators, got "${yearCell}"`);
    const hdrs = await p2.locator(".vgrid-hcell.num").count();
    if (hdrs < 2) throw new Error("numeric headers should be right-aligned (.num)");
    for (let c = 3; c <= 4; c++) {
      // Read text + alignment from the same live element in one evaluation, retrying: the virtual
      // grid re-renders rows when formats load, which can detach a previously located cell.
      const handle = await p2.waitForFunction(
        (col) => {
          const e = document.querySelector(`.vgrid-cell[data-r="0"][data-c="${col}"]`);
          if (!e || !e.isConnected) return null;
          const align = getComputedStyle(e).justifyContent;
          return /(flex|flow)-end/.test(align) ? { t: e.innerText.trim(), align } : null;
        },
        c,
        { timeout: 5000 },
      ).catch(() => null);
      if (!handle) throw new Error(`numbers must be right-aligned: col ${c}`);
      const { t } = await handle.jsonValue();
      if (/\d{6,}|\.\d{5,}/.test(t)) throw new Error(`float artefact in grid: ${t}`);
    }
    await p2.waitForSelector("#chart-suggest .suggest-chip", { timeout: 5000 });
    const sug = await p2.locator("#chart-suggest .suggest-chip").count();
    if (sug < 2 || sug > 3) throw new Error(`expected 2-3 chart suggestions, got ${sug}`);
    await p2.screenshot({ path: path.join(screenshotsDir, "11-sample-data.png") });
    await p2.locator("#chart-suggest .suggest-chip").first().click();
    await p2.waitForSelector("#cb-chart-canvas canvas", { timeout: 10000 });
    await p2.waitForFunction(() => document.querySelectorAll("#chart-list .nav-item").length === 1, null, { timeout: 5000 });
    // changing source clears a title derived from the old source but keeps a user-typed one
    if ((await p2.inputValue("#cb-title-input")) !== "Revenue by Region") throw new Error("suggested chart should carry its derived title");
    await p2.setInputFiles("#file-input", otherCsv);
    await p2.waitForFunction(() => [...document.querySelectorAll("#table-list .nav-name")].some((e) => e.textContent === "other"), null, { timeout: 15000 });
    await p2.waitForTimeout(1200); // the import flow switches back to the Table tab when it settles
    await p2.click("#tab-charts");
    await p2.selectOption("#cb-table-select", "other");
    await p2.waitForFunction(() => document.querySelector("#cb-title-input").value === "", null, { timeout: 3000 });
    await p2.fill("#cb-title-input", "My own title");
    await p2.selectOption("#cb-table-select", "sample_sales");
    await p2.waitForTimeout(300);
    if ((await p2.inputValue("#cb-title-input")) !== "") throw new Error("source change must clear stale title");
    await p2.click("#tab-dashboard");
    await p2.waitForSelector(".dash-card .dash-chart canvas", { timeout: 10000 });
    const t2 = (await p2.locator(".dash-card-title").first().innerText()).trim();
    if (t2 !== "Revenue by Region") throw new Error(`suggested chart should carry a readable title, got "${t2}"`);
    await p2.waitForTimeout(350);
    await p2.screenshot({ path: path.join(screenshotsDir, "12-dashboard-suggested.png") });
    if (errs2.length) throw new Error(`Page errors on first-run flow: ${errs2.join("; ")}`);
    console.log("First-run onboarding, sample data, number formatting and auto-chart suggestions verified");
  } finally {
    await stopServer(second.proc);
    fs.rmSync(emptyDir, RM);
  }

  // ---- Dashboard v2: create, slicer, cross-filter, drag-resize, save, reload ----
  const dashDir = fs.mkdtempSync(path.join(os.tmpdir(), "kalq-studio-dash-"));
  fs.mkdirSync(path.join(dashDir, "data"), { recursive: true });
  fs.copyFileSync(path.join(tmpDir, "data/sales.csv"), path.join(dashDir, "data/sales.csv"));
  fs.copyFileSync(path.join(tmpDir, "project.yaml"), path.join(dashDir, "project.yaml"));
  const third = await startServer(dashDir);
  try {
    const token = third.url.match(/token=([a-f0-9]+)/)[1];
    const base = third.url.split("/?")[0];
    const post = await fetch(`${base}/api/chart`, {
      method: "POST",
      headers: { "x-kalq-token": token, "content-type": "application/json" },
      body: JSON.stringify({ table: "Sales", save: "rev_by_region", spec: { mark: "bar", title: "Revenue by Region", encodings: { x: { field: "Region" }, y: { field: "Money Amount", aggregate: "sum" } } } }),
    });
    if (!post.ok) throw new Error(`chart seed failed ${post.status}`);
    const p3 = await browser.newPage({ viewport: { width: 1360, height: 860 } });
    const errs3 = [];
    p3.on("pageerror", (e) => errs3.push(e.message));
    await p3.goto(third.url, { waitUntil: "networkidle" });
    await p3.click("#dash-new-btn");
    await p3.fill(".dash-dialog input", "Sales board");
    await p3.click(".dash-dialog button[type=submit]");
    await p3.waitForSelector("#dash2-save", { timeout: 5000 });
    // filter definition
    await p3.click("#dash2-filters-btn");
    await p3.click("#dfe-add");
    await p3.fill('.dash-dialog input[aria-label="Filter label"]', "Region");
    await p3.fill('.dash-dialog input[aria-label="Filter column"]', "Region");
    await p3.click('.dash-dialog button[type=submit]');
    await p3.waitForSelector('.dfilter[data-filter="region"]');
    // 3 tiles: saved chart, KPI, text
    await p3.click("#dash2-add");
    await p3.click('.dpick[data-add="chart"]');
    await p3.selectOption('.dash-dialog select[data-f="chart"]', "rev_by_region");
    await p3.click(".dash-dialog button[type=submit]");
    await p3.click("#dash2-add");
    await p3.click('.dpick[data-add="kpi"]');
    await p3.fill('.dash-dialog input[data-f="title"]', "Revenue");
    await p3.fill('.dash-dialog textarea[data-f="sql"]', 'SELECT Region, "Money Amount" AS v FROM Sales ORDER BY 1');
    await p3.click(".dash-dialog button[type=submit]");
    await p3.click("#dash2-add");
    await p3.click('.dpick[data-add="text"]');
    await p3.fill('.dash-dialog textarea[data-f="markdown"]', "**Source:** demo <img src=x onerror=alert(1)>");
    await p3.click(".dash-dialog button[type=submit]");
    await p3.waitForSelector(".dtile-chart canvas", { timeout: 10000 });
    await p3.waitForSelector(".kpi-value");
    await p3.waitForFunction(() => document.querySelectorAll(".dtile").length === 3, null, { timeout: 5000 });
    await p3.waitForSelector(".dtile-md strong", { timeout: 5000 });
    if ((await p3.locator(".dtile-md img").count()) !== 0) throw new Error("markdown must not inject HTML");
    if ((await p3.locator(".dtile-md strong").count()) !== 1) throw new Error("markdown bold should render");
    // resize in edit mode (drag the SE handle two columns / one row)
    const chartTile = p3.locator('.dtile[data-id="chart1"]');
    const before = await chartTile.boundingBox();
    const hb = await chartTile.locator(".dtile-rs-se").boundingBox();
    await p3.mouse.move(hb.x + hb.width / 2, hb.y + hb.height / 2);
    await p3.mouse.down();
    await p3.mouse.move(hb.x + hb.width / 2 + 60, hb.y + hb.height / 2 + 40, { steps: 4 });
    await p3.mouse.move(hb.x + hb.width / 2 + 180, hb.y + hb.height / 2 + 100, { steps: 6 });
    await p3.mouse.up();
    await p3.waitForTimeout(300);
    const after = await chartTile.boundingBox();
    if (!(after.width > before.width + 60 && after.height > before.height + 40)) throw new Error(`drag-resize had no effect: ${JSON.stringify({ before, after })}`);
    await p3.screenshot({ path: path.join(screenshotsDir, "13-dashboard-edit.png") });
    await p3.click("#dash2-save");
    await p3.waitForSelector("#dash2-edit", { timeout: 5000 });
    // slicer through the filter bar
    await p3.click('.dfilter[data-filter="region"]');
    await p3.locator(".kpop-filter .dfw-row", { hasText: "North" }).click();
    await p3.waitForSelector('.dchip[data-chip="region"]');
    await p3.keyboard.press("Escape");
    await p3.waitForFunction(() => /\d+ tiles/.test(document.getElementById("dash2-status").textContent), null, { timeout: 5000 });
    const status = await p3.locator("#dash2-status").innerText();
    if (!/3 tiles · \d+ ms/.test(status)) throw new Error(`status line wrong: ${status}`);
    await p3.waitForFunction(() => document.querySelector(".kpi-value")?.textContent.trim() === "100", null, { timeout: 5000 });
    await p3.click("#dash2-clear-all");
    await p3.waitForFunction(() => document.querySelector(".kpi-value")?.textContent.trim() === "150", null, { timeout: 5000 });
    // cross-filter: click the "East" bar (after the entrance animation settles)
    await p3.waitForTimeout(1200);
    const pt = await p3.evaluate(() => {
      const el = document.querySelector('.dtile[data-id="chart1"] .dtile-chart');
      const inst = window.echarts.getInstanceByDom(el);
      const r = el.getBoundingClientRect();
      const [px, py] = inst.convertToPixel({ xAxisIndex: 0, yAxisIndex: 0 }, ["East", 10]);
      return { x: r.left + px, y: r.top + py };
    });
    await p3.mouse.click(pt.x, pt.y);
    await p3.waitForSelector(".dchip.cross", { timeout: 5000 });
    // apply the slicer again so URL/localStorage carry filter state, then screenshots and reload
    await p3.click('.dfilter[data-filter="region"]');
    await p3.locator(".kpop-filter .dfw-row", { hasText: "West" }).click();
    await p3.keyboard.press("Escape");
    await p3.waitForTimeout(400);
    await p3.screenshot({ path: path.join(screenshotsDir, "13-dashboard-light.png") });
    await p3.click("#theme-toggle");
    await p3.waitForTimeout(900);
    await p3.screenshot({ path: path.join(screenshotsDir, "13-dashboard-dark.png") });
    await p3.click("#theme-toggle");
    await p3.waitForTimeout(400);
    const hash = await p3.evaluate(() => location.hash);
    if (!/dash=sales-board/.test(hash) || !/f=/.test(decodeURIComponent(hash)) || !/West/.test(decodeURIComponent(hash))) throw new Error(`URL hash missing filter state: ${hash}`);
    await p3.reload({ waitUntil: "networkidle" });
    await p3.waitForSelector('.dtile[data-id="chart1"] canvas', { timeout: 10000 });
    await p3.waitForSelector('.dchip[data-chip="region"]');
    const persisted = await p3.locator('.dtile[data-id="chart1"]').boundingBox();
    if (Math.abs(persisted.width - after.width) > 3 || Math.abs(persisted.height - after.height) > 3) throw new Error(`layout not persisted: ${JSON.stringify({ after, persisted })}`);
    if (!(await p3.locator(".dchip.cross").count())) throw new Error("cross-filter should be restored from the URL");
    if (!/West/.test(await p3.locator('.dchip[data-chip="region"]').innerText())) throw new Error("slicer state lost on reload");
    // rename + delete from the list
    await p3.click('button[aria-label^="Rename Sales board"]');
    await p3.fill(".dash-dialog input", "Sales board 2");
    await p3.click(".dash-dialog button[type=submit]");
    await p3.waitForSelector('#dash-list .nav-name:has-text("Sales board 2")');
    if (errs3.length) throw new Error(`Dashboard page errors: ${errs3.join("; ")}`);
    console.log("Dashboard v2: create, slicer, cross-filter, drag-resize, save, reload and URL state verified");
  } finally {
    await stopServer(third.proc);
    fs.rmSync(dashDir, RM);
  }

  // ---- Dashboard interactions: edit-mode Filter/Highlight/None per source, view-mode dim + notes ----
  const ixDir = fs.mkdtempSync(path.join(os.tmpdir(), "kalq-studio-ix-"));
  fs.mkdirSync(path.join(ixDir, "data"), { recursive: true });
  fs.copyFileSync(path.join(tmpDir, "data/sales.csv"), path.join(ixDir, "data/sales.csv"));
  fs.writeFileSync(path.join(ixDir, "project.yaml"), "name: DemoSales\nversion: 1\ntables:\n  - name: Sales\n    source:\n      path: data/sales.csv\n    format: csv\n");
  const srv =await startServer(ixDir);
  try {
    const token = srv.url.match(/token=([a-f0-9]+)/)[1];
    const base = srv.url.split("/?")[0];
    const api = async (p, body, method = "POST") => {
      const r = await fetch(`${base}${p}`, { method, headers: { "x-kalq-token": token, "content-type": "application/json" }, body: body ? JSON.stringify(body) : undefined });
      if (!r.ok) throw new Error(`${method} ${p} -> ${r.status} ${await r.text()}`);
      return (await r.json()).data;
    };
    const seed = (save, title, x, y) => api("/api/chart", { table: "Sales", save, spec: { mark: "bar", title, encodings: { x: { field: x }, y: { field: y, aggregate: "sum" } } } });
    await seed("rev_by_region", "Revenue by Region", "Region", "Money Amount");
    await seed("units_by_region", "Units by Region", "Region", "Units");
    await seed("units_by_cat", "Units by Category", "Category 1", "Units");
    const tiles = [
      { id: "chart1", kind: "chart", chart: "rev_by_region", x: 0, y: 0, w: 6, h: 4 },
      { id: "chart2", kind: "chart", chart: "units_by_region", x: 6, y: 0, w: 6, h: 4 },
      { id: "chart3", kind: "chart", chart: "units_by_cat", x: 0, y: 4, w: 4, h: 3 },
      { id: "kpi1", kind: "kpi", title: "Last region revenue", sql: 'SELECT Region, "Money Amount" AS v FROM Sales ORDER BY 1', x: 4, y: 4, w: 4, h: 3 },
      { id: "table1", kind: "table", title: "Units table", sql: "SELECT Region, Units FROM Sales ORDER BY 1", x: 8, y: 4, w: 4, h: 3 },
    ];
    await api("/api/dashboards/ix-board", { dashboard: { name: "ix-board", title: "Interactions board", version: 2, filters: [], cross_filter: true, pages: [{ id: "page1", title: "Overview", columns: 12, tiles }] } }, "PUT");

    const pg = await browser.newPage({ viewport: { width: 1440, height: 900 } });
    const errs = [];
    pg.on("pageerror", (e) => errs.push(e.message));
    const theme = async (dark) => {
      const isDark = await pg.evaluate(() => document.querySelector('meta[name="color-scheme"]')?.content === "dark");
      if (isDark !== dark) {
        await pg.click("#theme-toggle");
        await pg.waitForTimeout(900);
      }
    };
    await pg.goto(`${srv.url}#dash=ix-board`, { waitUntil: "networkidle" });
    await pg.click("#tab-dashboard").catch(() => {});
    await pg.waitForSelector('.dtile[data-id="chart1"] .dtile-chart canvas', { timeout: 10000 });
    // --- edit mode: Interactions toggle, pick the source, set targets
    await pg.click("#dash2-edit");
    await pg.click("#dash2-interact");
    await pg.waitForSelector("#dash2-ixbar:not([hidden])");
    if ((await pg.getAttribute("#dash2-interact", "aria-pressed")) !== "true") throw new Error("Interactions toggle not pressed");
    if (!(await pg.locator('.dtile[data-id="chart1"].ix-pick').count())) throw new Error("chart tile should be pickable as a source");
    await pg.locator('.dtile[data-id="chart1"]').click({ position: { x: 200, y: 150 } });
    await pg.waitForSelector('.dtile[data-id="chart1"].ix-source');
    if (!/Clicks here affect/.test(await pg.locator('.dtile[data-id="chart1"] .ix-pill-source').innerText())) throw new Error("source label missing");
    const seg = (id) => pg.locator(`.dtile[data-id="${id}"] .ix-seg`);
    if ((await seg("chart2").locator(".ix-opt.on").getAttribute("data-mode")) !== "filter") throw new Error("default target mode should be filter");
    if (!(await seg("kpi1").locator('.ix-opt[data-mode="highlight"]').isDisabled())) throw new Error("KPI cannot highlight");
    await seg("chart2").getByRole("radio", { name: "Highlight" }).click();
    await seg("chart3").getByRole("radio", { name: "Highlight" }).click();
    await seg("kpi1").getByRole("radio", { name: "None" }).click();
    if ((await seg("chart2").getByRole("radio", { name: "Highlight" }).getAttribute("aria-checked")) !== "true") throw new Error("Highlight not checked");
    // keyboard + undo: arrow moves table1 to highlight, Ctrl+Z restores filter
    await seg("table1").getByRole("radio", { name: "Filter" }).focus();
    await pg.keyboard.press("ArrowRight");
    await pg.waitForSelector('.dtile[data-id="table1"] .ix-opt.on[data-mode="highlight"]');
    await pg.keyboard.press("ControlOrMeta+z");
    await pg.waitForSelector('.dtile[data-id="table1"] .ix-opt.on[data-mode="filter"]');
    await pg.mouse.move(5, 5);
    await theme(false);
    await pg.screenshot({ path: path.join(screenshotsDir, "20-dashboard-interactions-light.png") });
    await theme(true);
    await pg.screenshot({ path: path.join(screenshotsDir, "20-dashboard-interactions-dark.png") });
    await theme(false);
    // per-tile default via the settings dialog
    await pg.keyboard.press("Escape"); // deselect source
    await pg.waitForSelector(".dtile.ix-source", { state: "detached" });
    await pg.keyboard.press("Escape"); // leave interactions mode
    await pg.waitForSelector("#dash2-ixbar", { state: "hidden" });
    await pg.click('.dtile[data-id="table1"] button[aria-label="Settings tile"]');
    await pg.selectOption('.dash-dialog select[data-f="interaction"]', "filter");
    await pg.click(".dash-dialog button[type=submit]");
    await pg.click("#dash2-save");
    await pg.waitForSelector("#dash2-edit", { timeout: 5000 });
    const saved = (await api("/api/dashboards/ix-board", null, "GET")).dashboard.pages[0].tiles;
    const ix = Object.fromEntries(saved.map((t) => [t.id, t.interactions]));
    if (ix.chart2?.chart1 !== "highlight" || ix.chart3?.chart1 !== "highlight" || ix.kpi1?.chart1 !== "none" || ix.table1 !== undefined) throw new Error(`interactions not saved: ${JSON.stringify(ix)}`);
    // --- view mode: click East on the source
    await pg.waitForSelector('.dtile[data-id="chart1"] .dtile-chart canvas');
    await pg.waitForFunction(() => document.querySelector('.dtile[data-id="kpi1"] .kpi-value')?.textContent.trim() === "150", null, { timeout: 5000 });
    await pg.waitForTimeout(1200);
    const pt = await pg.evaluate(() => {
      const el = document.querySelector('.dtile[data-id="chart1"] .dtile-chart');
      const inst = window.echarts.getInstanceByDom(el);
      const r = el.getBoundingClientRect();
      const [px, py] = inst.convertToPixel({ xAxisIndex: 0, yAxisIndex: 0 }, ["East", 10]);
      return { x: r.left + px, y: r.top + py };
    });
    await pg.mouse.click(pt.x, pt.y);
    await pg.waitForSelector(".dchip.cross", { timeout: 5000 });
    // filter (default): table shows only East
    await pg.waitForFunction(() => document.querySelectorAll('.dtile[data-id="table1"] tbody tr').length === 1, null, { timeout: 5000 });
    // none: KPI unchanged
    if ((await pg.locator('.dtile[data-id="kpi1"] .kpi-value').innerText()).trim() !== "150") throw new Error("None target must ignore the click");
    // highlight: chart2 keeps all 5 bars, non-East dimmed
    await pg.waitForFunction(() => document.querySelector('.dtile[data-id="chart2"]')?.classList.contains("highlighting"), null, { timeout: 5000 });
    const dim = await pg.evaluate(() => {
      const inst = window.echarts.getInstanceByDom(document.querySelector('.dtile[data-id="chart2"] .dtile-chart'));
      const o = inst.getOption();
      const cats = o.xAxis[0].data.map((d) => (typeof d === "object" ? d.value : d));
      return o.series[0].data.map((d, i) => [cats[i], d?.itemStyle?.opacity ?? 1]);
    });
    if (dim.length !== 5 || !dim.every(([c, o]) => (c === "East" ? o === 1 : o < 0.5))) throw new Error(`highlight dimming wrong: ${JSON.stringify(dim)}`);
    // note: chart3 cannot show Region
    const note = pg.locator('.dtile[data-id="chart3"] .dtile-note');
    await note.waitFor({ state: "visible", timeout: 5000 });
    if (!/Region/.test(await note.getAttribute("aria-label"))) throw new Error("cross note should name the field");
    await note.click();
    await pg.waitForSelector(".kpop-tnote");
    await pg.waitForTimeout(400);
    await pg.screenshot({ path: path.join(screenshotsDir, "20-dashboard-highlight-light.png") });
    await pg.keyboard.press("Escape"); // closes the note, keeps the selection
    await pg.waitForSelector(".kpop-tnote", { state: "detached" });
    if (!(await pg.locator(".dchip.cross").count())) throw new Error("Esc that closes a popover must not clear the selection");
    await theme(true);
    await pg.waitForFunction(() => document.querySelector('.dtile[data-id="chart2"]')?.classList.contains("highlighting"), null, { timeout: 5000 });
    await pg.waitForTimeout(600);
    await note.click();
    await pg.waitForSelector(".kpop-tnote");
    await pg.waitForTimeout(400);
    await pg.screenshot({ path: path.join(screenshotsDir, "20-dashboard-highlight-dark.png") });
    await pg.keyboard.press("Escape");
    await theme(false);
    // Esc clears the selection
    await pg.locator('.dtile[data-id="chart2"]').focus();
    await pg.keyboard.press("Escape");
    await pg.waitForSelector(".dchip.cross", { state: "detached", timeout: 5000 });
    await pg.waitForFunction(() => document.querySelectorAll('.dtile[data-id="table1"] tbody tr').length === 5, null, { timeout: 5000 });
    if (errs.length) throw new Error(`page errors: ${errs.join("; ")}`);
    console.log("Dashboard interactions: edit-mode filter/highlight/none, save, view-mode filter/dim/none, note and Esc verified");
    await pg.close();
  } finally {
    await stopServer(srv.proc);
    fs.rmSync(ixDir, RM);
  }

  // ---- Dashboard platform: parameters + play, KPI on_click, map/rank drill + Back, multi chips,
  //      gallery + bookmark, profile actions, then the offline export opened from file:// ----
  const pmDir = fs.mkdtempSync(path.join(os.tmpdir(), "kalq-studio-params-"));
  fs.mkdirSync(path.join(pmDir, "data"), { recursive: true });
  fs.mkdirSync(path.join(pmDir, "dashboards"), { recursive: true });
  {
    const rows = ["iso3,country,year,gdp,inflation"];
    const base = { USA: ["United States", 20000, 2.1], CHN: ["China", 14000, 3.2], DEU: ["Germany", 4000, 1.4], JPN: ["Japan", 5000, 0.6], BRA: ["Brazil", 1900, 6.5] };
    for (const [iso, [name, g, inf]] of Object.entries(base)) for (let y = 2018; y <= 2022; y++) rows.push(`${iso},${name},${y},${g + (y - 2018) * g * 0.04},${(inf + (y % 3) * 0.7).toFixed(2)}`);
    fs.writeFileSync(path.join(pmDir, "data/econ.csv"), rows.join("\n") + "\n");
  }
  fs.writeFileSync(path.join(pmDir, "project.yaml"), "name: Econ\nversion: 1\ntables:\n  - name: econ\n    source:\n      path: data/econ.csv\n    format: csv\n");
  fs.writeFileSync(
    path.join(pmDir, "dashboards/atlas.yaml"),
    `name: atlas
title: Mini atlas
version: 2
parameters:
- {id: year, label: Year, kind: select, values: {sql: "SELECT DISTINCT year FROM econ ORDER BY year"}, default: last, play: true}
- id: metric
  label: Indicator
  kind: select
  options:
  - {label: GDP, value: gdp, format: {prefix: "$", suffix: "B", decimals: 0}}
  - {label: Inflation, value: inflation, format: {suffix: "%", decimals: 1}}
  default: gdp
- {id: country, label: Economy, kind: select, values: {sql: "SELECT iso3, any_value(country) FROM econ GROUP BY iso3 ORDER BY 2"}, default: USA}
- {id: countries, label: Economies, kind: multi, values: {sql: "SELECT DISTINCT country FROM econ ORDER BY 1"}, default: [United States, China], max: 3}
pages:
- id: overview
  title: Overview
  tiles:
  - {id: heading, kind: text, x: 0, y: 0, w: 12, h: 1, markdown: "## Mini atlas\\nFive economies · {{year.label}}"}
  - {id: kpi_gdp, kind: kpi, x: 0, y: 1, w: 6, h: 2, title: Total GDP, sql: "SELECT year, sum(gdp) AS v FROM econ WHERE year <= {{year}} GROUP BY 1 ORDER BY 1", on_click: {set: metric, value: gdp}}
  - {id: kpi_inf, kind: kpi, x: 6, y: 1, w: 6, h: 2, title: Median inflation, sql: "SELECT year, median(inflation) AS v FROM econ WHERE year <= {{year}} GROUP BY 1 ORDER BY 1", format: {suffix: "%", decimals: 1}, on_click: {set: metric, value: inflation}}
  - id: map
    kind: chart
    x: 0
    y: 3
    w: 8
    h: 6
    title: "{{metric.label}} map · {{year.label}}"
    spec:
      mark: choropleth
      source: {sql: "SELECT iso3, {{metric}} AS value FROM econ WHERE year = {{year}}"}
      encodings: {geo: {field: iso3}, color: {field: value}}
      color_scale: {type: quantile, steps: 3}
    on_click: {drill: profile, set: country, from: name}
  - {id: top, kind: rank, x: 8, y: 3, w: 4, h: 6, title: "Top · {{metric.label}} · {{year.label}}", sql: "SELECT country AS label, {{metric}} AS value, iso3 AS sub FROM econ WHERE year = {{year}} ORDER BY value DESC", limit: 5, on_click: {drill: profile, set: country, from: sub}}
  - {id: tbl, kind: table, x: 0, y: 9, w: 12, h: 4, title: Data, search: true, sql: "SELECT country AS Economy, iso3 AS Code, gdp AS GDP FROM econ WHERE year = {{year}} ORDER BY gdp DESC"}
- id: compare
  title: Compare
  tiles:
  - id: lines
    kind: chart
    x: 0
    y: 0
    w: 12
    h: 5
    title: GDP
    spec:
      mark: line
      source: {sql: "SELECT year, country, gdp FROM econ WHERE country IN {{countries}} ORDER BY 1, 2"}
      encodings: {x: {field: year}, y: {field: gdp}, color: {field: country}}
- id: charts
  title: Charts
  tiles:
  - {id: cat, kind: gallery, x: 0, y: 0, w: 12, h: 6, title: Catalogue, groups: [{"Prices": [infl_line]}, {"Output": [gdp_bar]}]}
- id: profile
  title: Profile
  hidden: true
  back: true
  tiles:
  - {id: heading, kind: text, x: 0, y: 0, w: 12, h: 1, markdown: "## {{country.label}}\\nCountry profile"}
  - {id: hist, kind: table, x: 0, y: 1, w: 12, h: 4, title: "{{country.label}} history", sql: "SELECT year AS Year, gdp AS GDP, inflation AS Inflation FROM econ WHERE iso3 = {{country}} ORDER BY year DESC"}
`
  );
  const pm = await startServer(pmDir);
  try {
    const token = pm.url.match(/token=([a-f0-9]+)/)[1];
    const base = pm.url.split("/?")[0];
    const api = async (p, body, method = "POST") => {
      const r = await fetch(`${base}${p}`, { method, headers: { "x-kalq-token": token, "content-type": "application/json" }, body: body ? JSON.stringify(body) : undefined });
      if (!r.ok) throw new Error(`${method} ${p} -> ${r.status} ${await r.text()}`);
      return r;
    };
    await api("/api/chart", { table: "econ", save: "infl_line", spec: { mark: "line", title: "Inflation by economy", encodings: { x: { field: "year" }, y: { field: "inflation" }, color: { field: "country" } } } });
    await api("/api/chart", { table: "econ", save: "gdp_bar", spec: { mark: "bar", title: "GDP by economy", encodings: { x: { field: "country" }, y: { field: "gdp", aggregate: "sum" } } } });
    const pp = await browser.newPage({ viewport: { width: 1440, height: 900 } });
    const errsP = [];
    pp.on("pageerror", (e) => errsP.push(e.message));
    await pp.goto(`${pm.url}#dash=atlas`, { waitUntil: "networkidle" });
    await pp.waitForSelector('.dtile[data-id="top"] .kq-rank-row', { timeout: 15000 });
    // parameters render in the page heading; the hero text tile becomes the heading
    if ((await pp.textContent(".dash2-page-title")).trim() !== "Mini atlas") throw new Error("hero text tile should become the page heading");
    if ((await pp.textContent('.kq-param[data-param="year"] .kq-play-val')).trim() !== "2022") throw new Error("year should default to the last value");
    // play steps the year, pause stops it
    await pp.fill('.kq-param[data-param="year"] .kq-play-range', "0");
    await pp.dispatchEvent('.kq-param[data-param="year"] .kq-play-range', "input");
    await pp.waitForFunction(() => document.querySelector('.kq-param[data-param="year"] .kq-play-val').textContent.trim() === "2018");
    await pp.click('.kq-param[data-param="year"] .kq-play-btn');
    await pp.waitForFunction(() => +document.querySelector('.kq-param[data-param="year"] .kq-play-val').textContent >= 2020, null, { timeout: 6000 });
    await pp.click('.kq-param[data-param="year"] .kq-play-btn');
    const paused = await pp.textContent('.kq-param[data-param="year"] .kq-play-val');
    await pp.waitForTimeout(1200);
    if ((await pp.textContent('.kq-param[data-param="year"] .kq-play-val')) !== paused) throw new Error("pause should stop the year from advancing");
    if (!/[?&#]p=|%22year%22|"year"/.test(decodeURIComponent(await pp.evaluate(() => location.hash)))) throw new Error("params should persist in the URL");
    // KPI click switches the indicator (selected state + titles + rank values)
    await pp.click('.dtile[data-id="kpi_inf"]');
    await pp.waitForFunction(() => document.querySelector('.dtile[data-id="kpi_inf"]').classList.contains("selected"));
    await pp.waitForFunction(() => /Inflation/.test(document.querySelector('.dtile[data-id="top"]').textContent) && /%/.test(document.querySelector('.dtile[data-id="top"] .kq-rank-val').textContent), null, { timeout: 8000 });
    if ((await pp.inputValue('.kq-param[data-param="metric"] select').catch(() => null)) === "gdp") throw new Error("metric select should follow the KPI click");
    await pp.click('.dtile[data-id="kpi_gdp"]');
    await pp.waitForFunction(() => /\$/.test(document.querySelector('.dtile[data-id="top"] .kq-rank-val')?.textContent || ""), null, { timeout: 8000 });
    // map click drills to the profile page; Back returns
    await pp.waitForFunction(() => window.echarts?.getInstanceByDom(document.querySelector('.dtile[data-id="map"] .dtile-chart')));
    await pp.waitForTimeout(600);
    const pt = await pp.evaluate(() => {
      const el = document.querySelector('.dtile[data-id="map"] .dtile-chart');
      const inst = window.echarts.getInstanceByDom(el);
      const xy = inst.convertToPixel({ seriesIndex: 0 }, [10.4, 51.1]); // Germany
      const r = el.getBoundingClientRect();
      return { x: r.left + xy[0], y: r.top + xy[1] };
    });
    await pp.mouse.click(pt.x, pt.y);
    await pp.waitForFunction(() => /Germany/.test(document.querySelector(".dash2-page-title")?.textContent || ""), null, { timeout: 8000 });
    if (!(await pp.isVisible("#dash2-backbtn"))) throw new Error("drill page should show Back");
    await pp.waitForFunction(() => /Germany history/.test(document.querySelector('.dtile[data-id="hist"]')?.textContent || ""));
    await pp.click("#dash2-backbtn");
    await pp.waitForFunction(() => /Mini atlas/.test(document.querySelector(".dash2-page-title")?.textContent || ""));
    // rank click drills too; the profile offers "Add to comparison"
    await pp.click('.dtile[data-id="top"] .kq-rank-row[data-label="Japan"]');
    await pp.waitForFunction(() => /Japan/.test(document.querySelector(".dash2-page-title")?.textContent || ""));
    await pp.click('[data-action="add"]');
    await pp.waitForSelector('.kq-param[data-param="countries"] .kq-chip', { timeout: 8000 });
    const chips = await pp.$$eval('.kq-param[data-param="countries"] .kq-chip', (els) => els.map((e) => e.textContent.trim()));
    if (chips.join("|") !== "United States|China|Japan") throw new Error(`Add to comparison should append Japan, got ${chips}`);
    // multi chips: remove one, then add via the search dialog (max 3)
    await pp.click('.kq-param[data-param="countries"] .kq-chip:has-text("China") .kq-chip-x');
    await pp.waitForFunction(() => document.querySelectorAll('.kq-param[data-param="countries"] .kq-chip').length === 2);
    await pp.click('.kq-param[data-param="countries"] [data-add="countries"]');
    await pp.fill(".kq-pal-input", "bra");
    await pp.click('.kq-pal-item:has-text("Brazil")');
    await pp.waitForFunction(() => /Brazil/.test(document.querySelector('.kq-param[data-param="countries"]').textContent));
    await pp.waitForFunction(() => {
      const el = document.querySelector('.dtile[data-id="lines"] .dtile-chart');
      const o = el && window.echarts.getInstanceByDom(el)?.getOption();
      return o && o.series.map((s) => s.name).sort().join() === "Brazil,Japan,United States";
    }, null, { timeout: 8000 });
    // gallery: topic tabs in authored order, open a chart, bookmark it
    await pp.click('.dash2-tabs [data-page="charts"], .dash2-tabs button:has-text("Charts")');
    await pp.waitForSelector(".kq-gcard[data-chart]", { timeout: 8000 });
    const tabs = await pp.$$eval(".kq-gtab", (els) => els.map((e) => e.dataset.group || e.textContent.trim()));
    if (tabs.indexOf("Prices") > tabs.indexOf("Output")) throw new Error(`gallery tabs should keep the authored order: ${tabs}`);
    await pp.click('.kq-gcard[data-chart="gdp_bar"] .kq-gstar');
    await pp.waitForFunction(() => /Saved \(1\)/.test(document.querySelector(".kq-gtabs").textContent));
    await pp.click('.kq-gcard[data-chart="infl_line"]');
    await pp.waitForSelector(".kq-chart-modal[open] canvas", { timeout: 8000 });
    await pp.keyboard.press("Escape");
    // "/" search palette jumps to a value's drill target
    await pp.keyboard.press("/");
    await pp.fill(".kq-pal-input", "germany");
    await pp.waitForSelector('.kq-pal-item[data-kind="param"]');
    await pp.keyboard.press("Enter");
    await pp.waitForFunction(() => /Germany/.test(document.querySelector(".dash2-page-title")?.textContent || ""), null, { timeout: 8000 });
    if (errsP.length) throw new Error(`Dashboard params page errors: ${errsP.join("; ")}`);

    // offline export: open from file://, play the year and drill to the profile and back
    const html = await (await api("/api/dashboards/atlas/export", null, "GET")).text();
    const offFile = path.join(pmDir, "atlas-offline.html");
    fs.writeFileSync(offFile, html);
    const po = await browser.newPage({ viewport: { width: 1440, height: 900 } });
    const errsO = [];
    po.on("pageerror", (e) => errsO.push(e.message));
    await po.goto(`file://${offFile}`);
    await po.waitForSelector('.kq-tile[data-tile="top"] .kq-rank-row', { timeout: 15000 });
    await po.fill(".kq-play-range", "0");
    await po.dispatchEvent(".kq-play-range", "input");
    await po.waitForFunction(() => document.querySelector(".kq-play-val").textContent.trim() === "2018");
    await po.click(".kq-play-btn");
    await po.waitForFunction(() => +document.querySelector(".kq-play-val").textContent >= 2020, null, { timeout: 6000 });
    await po.click(".kq-play-btn");
    await po.click('.kq-tile[data-tile="kpi_inf"] .kq-kpi');
    await po.waitForFunction(() => /%/.test(document.querySelector('.kq-tile[data-tile="top"] .kq-rank-val').textContent));
    await po.click('.kq-tile[data-tile="top"] .kq-rank-row >> nth=0');
    await po.waitForFunction(() => document.querySelector("#kq-backbtn") && /history/.test(document.body.textContent));
    await po.click("#kq-backbtn");
    await po.waitForSelector('.kq-tile[data-tile="top"]');
    await po.click("#kq-dark");
    if (!(await po.evaluate(() => document.documentElement.classList.contains("kq-dark")))) throw new Error("offline dark toggle");
    if (errsO.length) throw new Error(`Offline export errors: ${errsO.join("; ")}`);
    await po.close();
    await pp.close();
    console.log("Dashboard platform: params + play, KPI on_click, map/rank drill + Back, multi chips, gallery + bookmark, search, offline export via file:// verified");
  } finally {
    await stopServer(pm.proc);
    fs.rmSync(pmDir, RM);
  }


  // ---- Formula QoL: autofill, signature tooltip, function browser, intent, table wizard, calc columns ----
  const fqDir = fs.mkdtempSync(path.join(os.tmpdir(), "kalq-studio-fq-"));
  fs.mkdirSync(path.join(fqDir, "data"), { recursive: true });
  fs.copyFileSync(path.join(tmpDir, "data/sales.csv"), path.join(fqDir, "data/sales.csv"));
  fs.copyFileSync(path.join(tmpDir, "project.yaml"), path.join(fqDir, "project.yaml"));
  const fourth = await startServer(fqDir);
  try {
    const pf = await browser.newPage({ viewport: { width: 1360, height: 860 } });
    const errsF = [];
    pf.on("pageerror", (e) => errsF.push(e.message));
    await pf.goto(fourth.url, { waitUntil: "networkidle" });
    await pf.waitForSelector(".vgrid-row", { timeout: 10000 });
    const shot = async (name) => {
      await pf.screenshot({ path: path.join(screenshotsDir, `${name}-light.png`) });
      await pf.emulateMedia({ colorScheme: "dark" });
      await pf.waitForTimeout(250);
      await pf.screenshot({ path: path.join(screenshotsDir, `${name}-dark.png`) });
      await pf.emulateMedia({ colorScheme: "light" });
      await pf.waitForTimeout(150);
    };
    const val = () => pf.inputValue("#formula-input");

    // F1. Autocomplete, accept with Tab, signature tooltip with the active argument advancing on commas
    await pf.click("#formula-input");
    await pf.keyboard.type("=SUMI");
    await pf.waitForSelector(".fe-pop:not([hidden]) .fe-item", { timeout: 5000 });
    const items = await pf.locator(".fe-pop .fe-item .fe-label").allInnerTexts();
    if (!items.includes("SUMIFS")) throw new Error(`autocomplete should offer SUMIFS, got ${items.join(",")}`);
    for (let k = 0; k < 6 && (await pf.locator(".fe-pop .fe-item.sel .fe-label").innerText()) !== "SUMIFS"; k++) await pf.keyboard.press("ArrowDown");
    await pf.keyboard.press("Tab");
    if ((await val()) !== "=SUMIFS()") throw new Error(`Tab should accept SUMIFS, got ${await val()}`);
    await pf.waitForFunction(() => /SUMIFS\(/.test(document.querySelector(".fe-tip-sig")?.textContent || ""), null, { timeout: 5000 });
    const argText = () => pf.locator(".fe-arg-active").first().innerText();
    await pf.waitForFunction(() => /value_range/.test(document.querySelector(".fe-arg-active")?.textContent || ""), null, { timeout: 5000 });
    await pf.keyboard.type("Sales[");
    await pf.waitForFunction(() => [...document.querySelectorAll(".fe-pop .fe-item .fe-label")].some((e) => e.textContent === "Money Amount"), null, { timeout: 5000 });
    if (!(await pf.locator(".fe-pop .fe-type").count())) throw new Error("columns should carry type badges");
    await pf.screenshot({ path: path.join(screenshotsDir, "14-formula-autofill-light.png") });
    await pf.keyboard.type("Mon");
    await pf.waitForFunction(() => document.querySelector(".fe-pop .fe-item.sel .fe-label")?.textContent === "Money Amount", null, { timeout: 5000 });
    await pf.keyboard.press("Tab");
    if (!/^=SUMIFS\(Sales\[Money Amount\]\)$/.test(await val())) throw new Error(`column accept wrong: ${await val()}`);
    await pf.keyboard.type(",");
    await pf.waitForFunction(() => /criteria_range/.test(document.querySelector(".fe-arg-active")?.textContent || ""), null, { timeout: 5000 });
    await pf.keyboard.type("Sales[Un");
    await pf.waitForFunction(() => document.querySelector(".fe-pop .fe-item.sel .fe-label")?.textContent === "Units", null, { timeout: 5000 });
    await pf.keyboard.press("Tab");
    await pf.keyboard.type(",");
    await pf.waitForFunction(() => /^criteria(?!_)/.test(document.querySelector(".fe-arg-active")?.textContent.trim() || ""), null, { timeout: 5000 });
    await pf.keyboard.type('"');
    await pf.waitForSelector(".fe-pop .fe-item.kind-criteria", { timeout: 5000 });
    await pf.keyboard.type(">1");
    await pf.waitForFunction(() => [...document.querySelectorAll(".fe-pop .fe-item.kind-criteria .fe-label")].some((e) => e.textContent.includes(">10")), null, { timeout: 5000 });
    await pf.keyboard.press("Tab");
    const typed = await val();
    if (!/Sales\[Units\],\s*"?>10"?\)$/.test(typed) && !/">10"\)$/.test(typed)) throw new Error(`criteria accept wrong: ${typed}`);
    await pf.waitForFunction(() => /Valid/.test(document.querySelector("#formula-status")?.textContent || "") && /400/.test(document.querySelector("#formula-status")?.textContent || ""), null, { timeout: 8000 });
    await pf.keyboard.press("Escape");
    await pf.keyboard.press("Enter");
    await pf.waitForFunction(() => document.querySelector("#formula-value-out").textContent.trim() === "400", null, { timeout: 5000 });
    // a typo shows a red error with a suggestion
    await pf.fill("#formula-input", "=SUMIF(");
    await pf.fill("#formula-input", "=SUMMM(Sales[Units])");
    await pf.waitForFunction(() => document.querySelector("#formula-status")?.classList.contains("err"), null, { timeout: 8000 });
    // auto-close and skip-over
    await pf.fill("#formula-input", "");
    await pf.keyboard.type('=IF(1>0,"a');
    if ((await val()) !== '=IF(1>0,"a")') throw new Error(`auto-close quotes/brackets wrong: ${await val()}`);
    await pf.fill("#formula-input", "");
    console.log("Formula autofill, signature tooltip, validation and auto-close verified");

    // F2. Function browser: search finds MEDIANIFS and inserts it; also reachable from the palette
    await pf.keyboard.press("Control+Shift+F");
    await pf.waitForSelector("dialog.fb-dialog[open] .fb-search-input", { timeout: 5000 });
    await pf.fill(".fb-search-input", "MEDIANIFS");
    await pf.waitForSelector('.fb-fn[data-name="MEDIANIFS"]', { timeout: 5000 });
    await shot("15-function-browser");
    await pf.locator('.fb-fn[data-name="MEDIANIFS"] .fb-insert').first().click();
    await pf.waitForFunction(() => !document.querySelector("dialog.fb-dialog[open]"), null, { timeout: 3000 });
    if (!/^=MEDIANIFS\(/.test(await val())) throw new Error(`Insert should put MEDIANIFS in the bar, got ${await val()}`);
    await pf.keyboard.press("Escape");
    await pf.click("#formula-run-btn");
    await pf.waitForFunction(() => document.querySelector("#formula-value-out").textContent.trim() === "150", null, { timeout: 5000 }); // median of the YES rows
    await pf.keyboard.press("Control+k");
    await pf.fill(".palette-input", "function browser");
    await pf.waitForSelector(".palette-item .palette-label", { timeout: 3000 });
    await pf.keyboard.press("Enter");
    await pf.waitForSelector("dialog.fb-dialog[open]", { timeout: 3000 });
    // builder: pick SUMIFS, fill slots with a column picker and the criteria builder
    await pf.click('.fb-tab[data-tab="build"]');
    await pf.waitForSelector(".fb-build-formula", { timeout: 3000 });
    await pf.selectOption("#fb-fn-pick", "SUMIFS");
    await pf.locator(".fb-slot select").first().selectOption({ label: /Money Amount/ }).catch(async () => {
      const opt = await pf.locator(".fb-slot select").first().locator("option", { hasText: "Money Amount" }).getAttribute("value");
      await pf.locator(".fb-slot select").first().selectOption(opt);
    });
    await pf.locator(".crit-col").first().selectOption("Units");
    await pf.locator(".crit-op").first().selectOption("gt");
    await pf.locator(".crit-val").first().fill("10");
    await pf.locator(".crit-add").click();
    await pf.locator(".crit-col").nth(1).selectOption("Region");
    await pf.locator(".crit-op").nth(1).selectOption("in");
    await pf.locator(".crit-val").nth(1).fill("North, South, East");
    await pf.waitForFunction(() => /400|✓/.test(document.querySelector(".fb-build-out .fe-status")?.textContent || ""), null, { timeout: 8000 });
    const built = await pf.locator(".fb-build-formula").innerText();
    if (!/SUMIFS\(Sales\[Money Amount\], Sales\[Units\], ">10", Sales\[Region\], "North\|South\|East"\)/.test(built)) throw new Error(`builder formula wrong: ${built}`);
    await pf.click("#fb-build-insert");
    await pf.waitForFunction(() => !document.querySelector("dialog.fb-dialog[open]"), null, { timeout: 3000 });
    if (!/Sales\[Region\], "North\|South\|East"\)/.test(await val())) throw new Error("builder insert wrong");
    await pf.click("#formula-run-btn");
    await pf.waitForFunction(() => document.querySelector("#formula-value-out").textContent.trim() === "250", null, { timeout: 5000 });
    console.log("Function browser (MEDIANIFS), palette entry and formula builder verified");

    // F3. Describe what you want: intent box produces a working formula
    await pf.click("#fx-btn");
    await pf.click('.fb-tab[data-tab="describe"]');
    await pf.fill("#fb-intent", "median money amount where region is north");
    await pf.click("#fb-intent-go");
    await pf.waitForSelector(".fb-cand", { timeout: 8000 });
    const cand = await pf.locator(".fb-cand").first().innerText();
    if (!/MEDIAN/i.test(cand) || /Does not evaluate/.test(cand)) throw new Error(`intent candidate wrong: ${cand}`);
    await shot("16-describe-formula");
    await pf.locator(".fb-cand .fb-use").first().click();
    await pf.waitForFunction(() => !document.querySelector("dialog.fb-dialog[open]"), null, { timeout: 3000 });
    await pf.click("#formula-run-btn");
    await pf.waitForFunction(() => document.querySelector("#formula-value-out").textContent.trim() === "100", null, { timeout: 5000 });
    // plain English straight in the formula bar
    await pf.fill("#formula-input", "average money amount");
    await pf.press("#formula-input", "Enter");
    await pf.waitForSelector("#formula-intent .fb-cand", { timeout: 5000 });
    console.log("Describe-what-you-want (box and formula bar) verified");

    // F4. New table wizard: filtered table with a calculated field
    await pf.click("#new-table-btn");
    await pf.waitForSelector("dialog.tw-dialog[open] #tw-name", { timeout: 5000 });
    await pf.fill("#tw-name", "BigSales");
    await pf.locator(".tw-crit .crit-col").first().selectOption("Units");
    await pf.locator(".tw-crit .crit-op").first().selectOption("gt");
    await pf.locator(".tw-crit .crit-val").first().fill("10");
    await pf.click("#tw-add-calc");
    await pf.fill(".tw-calc-name", "Net");
    await pf.click(".tw-calc-formula");
    await pf.keyboard.type("=[@[Money Am");
    await pf.waitForSelector(".fe-pop .fe-item.kind-column", { timeout: 5000 });
    await pf.keyboard.press("Tab");
    await pf.keyboard.type("*0.9");
    await pf.waitForFunction(() => document.querySelectorAll(".tw-table tbody tr").length === 2 && /Net/.test(document.querySelector(".tw-table thead")?.textContent || ""), null, { timeout: 10000 });
    await shot("17-table-wizard");
    await pf.click("#tw-create");
    await pf.waitForFunction(() => [...document.querySelectorAll("#table-list .nav-name")].some((e) => e.textContent === "BigSales"), null, { timeout: 15000 });
    await pf.waitForFunction(() => document.querySelectorAll(".vgrid-row").length === 2, null, { timeout: 8000 });
    if (!(await pf.locator('.vgrid-hcell.calc', { hasText: "Net" }).count())) throw new Error("calculated field should render as an fx column");
    console.log("New table wizard (filter + calculated field) verified");

    // F5. Calculated columns from the column menu: add, edit, delete
    await pf.locator("#table-list .nav-item", { hasText: "Sales" }).first().click();
    await pf.waitForFunction(() => document.querySelectorAll(".vgrid-row").length === 5, null, { timeout: 8000 });
    await pf.locator(".vgrid-hcell", { hasText: "Units" }).click();
    await pf.click('#col-menu [data-col-action="add-calc"]');
    await pf.fill("#calc-name", "Double");
    await pf.fill("#calc-formula", "=[@Units]*2");
    await pf.waitForFunction(() => /Valid/.test(document.querySelector(".calc-dialog .fe-status")?.textContent || ""), null, { timeout: 8000 });
    await pf.click(".calc-dialog .btn-primary");
    await pf.waitForSelector('.vgrid-hcell.calc:has-text("Double")', { timeout: 8000 });
    await pf.locator(".vgrid-hcell.calc", { hasText: "Double" }).click();
    await pf.click("#col-edit-calc");
    await pf.fill("#calc-formula", "=[@Units]*3");
    await pf.click(".calc-dialog .btn-primary");
    await pf.waitForFunction(() => document.querySelector('.vgrid-cell[data-r="0"][data-c="4"]')?.textContent.trim() === "30", null, { timeout: 8000 });
    // manager: list shows it, then delete from the column menu
    await pf.locator(".vgrid-hcell.calc", { hasText: "Double" }).click();
    await pf.click('#col-menu [data-col-action="manage-calc"]');
    await pf.waitForSelector(".calc-manager .calc-item", { timeout: 5000 });
    await shot("18-calc-manager");
    await pf.keyboard.press("Escape");
    await pf.locator(".vgrid-hcell.calc", { hasText: "Double" }).click();
    await pf.click("#col-remove-calc");
    await pf.waitForFunction(() => !document.querySelector(".vgrid-hcell.calc"), null, { timeout: 8000 });
    // "+" at the end of the header opens the same dialog
    await pf.click("#grid-add-calc");
    await pf.waitForSelector("#calc-name", { timeout: 3000 });
    await pf.keyboard.press("Escape");
    console.log("Calculated columns add, edit, manage, delete verified");

    // F6. Quick filters speak the criteria language, with chips
    await pf.locator(".vgrid-hcell", { hasText: "Units" }).click();
    await pf.fill("#col-filter-val", "10..20");
    await pf.press("#col-filter-val", "Enter");
    await pf.waitForFunction(() => document.querySelectorAll(".vgrid-row").length === 2, null, { timeout: 5000 });
    const chip = await pf.locator("#active-filters .filter-chip").first().innerText();
    if (!/Units/.test(chip) || !/10 and 20/.test(chip)) throw new Error(`criteria chip wrong: ${chip}`);
    await pf.locator(".vgrid-hcell", { hasText: "Region" }).click();
    await pf.fill("#col-filter-val", "North|South");
    await pf.press("#col-filter-val", "Enter");
    await pf.waitForFunction(() => document.querySelectorAll(".vgrid-row").length === 1, null, { timeout: 5000 });
    await pf.locator("#active-filters .filter-chip button").first().click();
    await pf.locator("#active-filters .filter-chip button").first().click();
    await pf.waitForFunction(() => document.querySelectorAll(".vgrid-row").length === 5, null, { timeout: 5000 });
    console.log("Criteria quick filters and chips verified");
    if (errsF.length) throw new Error(`Formula QoL page errors: ${errsF.join("; ")}`);
  } finally {
    await stopServer(fourth.proc);
    fs.rmSync(fqDir, RM);
  }

  // ---- Model tab: import two tables, accept the suggested relationship, drag, reload, persist ----
  const mdDir = fs.mkdtempSync(path.join(os.tmpdir(), "kalq-studio-model-"));
  fs.writeFileSync(path.join(mdDir, "project.yaml"), "name: ModelDemo\nversion: 1\n");
  const mdSrc = fs.mkdtempSync(path.join(os.tmpdir(), "kalq-studio-model-src-"));
  fs.writeFileSync(path.join(mdSrc, "sales.csv"), ["Order ID,Customer ID,Amount", "1,C1,10", "2,C1,20", "3,C2,30", "4,C3,40", "5,C2,50", "6,C4,60"].join("\n") + "\n");
  fs.writeFileSync(path.join(mdSrc, "customers.csv"), ["Customer ID,Name,Region", "C1,Ann,North", "C2,Bob,South", "C3,Cy,East", "C4,Di,West", "C5,Ed,West"].join("\n") + "\n");
  const modelSrv = await startServer(mdDir);
  try {
    const mctx = await browser.newContext({ viewport: { width: 1360, height: 860 }, permissions: ["clipboard-read", "clipboard-write"], acceptDownloads: true });
    const pm = await mctx.newPage();
    const errsM = [];
    pm.on("pageerror", (e) => errsM.push(e.message));
    await pm.goto(modelSrv.url, { waitUntil: "networkidle" });
    await pm.setInputFiles("#file-input", [path.join(mdSrc, "sales.csv"), path.join(mdSrc, "customers.csv")]);
    await pm.waitForFunction(() => document.querySelectorAll("#table-list .nav-item").length === 2, null, { timeout: 15000 });
    // context menu entry
    await pm.locator('#table-list .nav-item:has-text("sales")').click({ button: "right" });
    await pm.click("#ctx-show-in-model");
    await pm.waitForSelector(".mcard", { timeout: 10000 });
    if ((await pm.locator(".mcard").count()) !== 2) throw new Error("model should show 2 table cards");
    if ((await pm.locator(".medge").count()) !== 0) throw new Error("no relationships yet");
    // suggestion panel
    await pm.click("#model-suggest-btn");
    await pm.waitForSelector(".m-sugg", { timeout: 10000 });
    const sugg = await pm.locator(".m-sugg").first().innerText();
    if (!/sales\.Customer ID/.test(sugg) || !/customers\.Customer ID/.test(sugg)) throw new Error(`unexpected suggestion: ${sugg}`);
    await pm.locator(".m-sugg .m-accept").first().click();
    await pm.waitForSelector(".medge", { timeout: 10000 });
    await pm.waitForTimeout(500);
    // drag the sales card
    const cardPos = async (pg, t) => pg.locator(`.mcard[data-t="${t}"]`).getAttribute("transform");
    const before = await cardPos(pm, "sales");
    const head = await pm.locator('.mcard[data-t="sales"] .mhead').boundingBox();
    await pm.mouse.move(head.x + 40, head.y + 20);
    await pm.mouse.down();
    await pm.mouse.move(head.x + 40, head.y + 60, { steps: 4 });
    await pm.mouse.move(head.x + 40, head.y + 150, { steps: 4 });
    await pm.mouse.up();
    const after = await cardPos(pm, "sales");
    if (before === after) throw new Error("dragging a card should move it");
    await pm.waitForTimeout(900);
    // reload: position and relationship persist
    await pm.reload({ waitUntil: "networkidle" });
    await pm.click("#tab-model");
    await pm.waitForSelector(".mcard", { timeout: 10000 });
    await pm.waitForSelector(".medge", { timeout: 10000 });
    const reloaded = await cardPos(pm, "sales");
    if (reloaded !== after) throw new Error(`card position not persisted: ${after} vs ${reloaded}`);
    const yaml = fs.readFileSync(path.join(mdDir, "project.yaml"), "utf8");
    if (!/relationships:/.test(yaml) || !/model_layout:/.test(yaml)) throw new Error("project.yaml should hold relationships and model_layout");
    // drag a column onto another table's column opens the dialog (compatible types analysed)
    const src = await pm.locator('.mcard[data-t="sales"] .mrow[data-c="Customer ID"]').boundingBox();
    const dst = await pm.locator('.mcard[data-t="customers"] .mrow[data-c="Name"]').boundingBox();
    await pm.mouse.move(src.x + 60, src.y + 8);
    await pm.mouse.down();
    await pm.mouse.move((src.x + dst.x) / 2, (src.y + dst.y) / 2, { steps: 6 });
    await pm.mouse.move(dst.x + 60, dst.y + 8, { steps: 6 });
    await pm.mouse.up();
    await pm.waitForSelector("#model-rel-dialog .m-analysis .m-av", { timeout: 8000 });
    await pm.screenshot({ path: path.join(screenshotsDir, "15-model-dialog.png") });
    await pm.keyboard.press("Escape");
    const clickEdge = async () => {
      const pt = await pm.evaluate(() => {
        const p = document.querySelector(".medge-hit");
        const q = p.getPointAtLength(p.getTotalLength() * 0.35);
        const m = p.getScreenCTM();
        return { x: q.x * m.a + q.y * m.c + m.e, y: q.x * m.b + q.y * m.d + m.f };
      });
      await pm.mouse.click(pt.x, pt.y);
    };
    // click the line: edit popover, deactivate, delete with Delete key
    await clickEdge();
    await pm.waitForSelector(".m-pop", { timeout: 3000 });
    await pm.locator(".m-pop button", { hasText: "Deactivate" }).click();
    await pm.waitForSelector(".medge.inactive", { timeout: 5000 });
    await clickEdge();
    await pm.keyboard.press("Delete");
    await pm.waitForFunction(() => document.querySelectorAll(".medge").length === 0, null, { timeout: 5000 });
    await pm.locator(".toast .toast-action", { hasText: "Undo" }).click();
    await pm.waitForSelector(".medge", { timeout: 5000 });
    // exports
    await pm.click("#model-export-btn");
    await pm.click("#model-export-mermaid");
    const mer = await pm.evaluate(() => navigator.clipboard.readText());
    if (!/erDiagram/.test(mer) || !/\}o(--|\.\.)\|\|/.test(mer)) throw new Error(`bad mermaid: ${mer}`);
    await pm.click("#model-export-btn");
    const [dl] = await Promise.all([pm.waitForEvent("download"), pm.click("#model-export-svg")]);
    const svgText = fs.readFileSync(await dl.path(), "utf8");
    if (!/<svg/.test(svgText) || !/sales/.test(svgText)) throw new Error("SVG export looks empty");
    await pm.click("#model-export-btn");
    const [dl2] = await Promise.all([pm.waitForEvent("download"), pm.click("#model-export-png")]);
    if (fs.statSync(await dl2.path()).size < 2000) throw new Error("PNG export looks empty");
    // keyboard: F fits
    await pm.locator(".m-stage").focus();
    await pm.keyboard.press("f");
    // screenshots light + dark
    await pm.mouse.move(5, 5);
    await pm.waitForTimeout(500);
    await pm.screenshot({ path: path.join(screenshotsDir, "15-model-light.png") });
    await pm.emulateMedia({ colorScheme: "dark" });
    await pm.waitForTimeout(300);
    await pm.screenshot({ path: path.join(screenshotsDir, "15-model-dark.png") });
    await pm.emulateMedia({ colorScheme: "light" });
    if (errsM.length) throw new Error(`Model page errors: ${errsM.join("; ")}`);
    console.log("Model tab: suggest, accept, drag, reload persistence, dialog, edit/deactivate/delete/undo, exports verified");

    // ---- 56 tables / 100 relationships: stays smooth ----
    const bigDir = fs.mkdtempSync(path.join(os.tmpdir(), "kalq-studio-model-big-"));
    fs.mkdirSync(path.join(bigDir, "data"));
    const dims = 50;
    const facts = 6;
    let yml = "name: Big\nversion: 1\ntables:\n";
    const rels = [];
    for (let n = 1; n <= dims; n++) {
      fs.writeFileSync(path.join(bigDir, `data/d${n}.csv`), "key,label,extra\n" + Array.from({ length: 10 }, (_, i) => `${i + 1},L${i},x`).join("\n") + "\n");
      yml += `  - name: d${n}\n    source:\n      path: data/d${n}.csv\n    format: csv\n`;
    }
    for (let f = 0; f < facts; f++) {
      const cols = Array.from({ length: dims }, (_, i) => `d${i + 1}_id`);
      fs.writeFileSync(path.join(bigDir, `data/f${f}.csv`), ["id," + cols.join(",")].concat(Array.from({ length: 10 }, (_, r) => [r + 1, ...cols.map(() => (r % 10) + 1)].join(","))).join("\n") + "\n");
      yml += `  - name: f${f}\n    source:\n      path: data/f${f}.csv\n    format: csv\n`;
    }
    for (let n = 1; n <= dims; n++) {
      for (const f of [n % facts, (n + 1) % facts]) {
        rels.push(`  - id: f${f}_d${n}\n    from: {table: f${f}, column: d${n}_id}\n    to: {table: d${n}, column: key}\n    cardinality: many_to_one\n    cross_filter: single\n    active: ${f === n % facts}\n`);
      }
    }
    yml += "relationships:\n" + rels.join("");
    fs.writeFileSync(path.join(bigDir, "project.yaml"), yml);
    const bigSrv = await startServer(bigDir);
    try {
      const pb = await mctx.newPage();
      const errsB = [];
      pb.on("pageerror", (e) => errsB.push(e.message));
      await pb.goto(bigSrv.url, { waitUntil: "networkidle" });
      await pb.click("#tab-model");
      await pb.waitForFunction((n) => document.querySelectorAll(".mcard").length === n, dims + facts, { timeout: 30000 });
      const edges = await pb.locator(".medge").count();
      if (edges !== dims * 2) throw new Error(`expected ${dims * 2} edges, got ${edges}`);
      await pb.waitForTimeout(600);
      await pb.screenshot({ path: path.join(screenshotsDir, "16-model-large.png") });
      // frame rate while zooming and panning
      await pb.evaluate(() => {
        window.__frames = 0;
        window.__t0 = performance.now();
        const tick = () => {
          window.__frames++;
          window.__raf = requestAnimationFrame(tick);
        };
        tick();
      });
      const box = await pb.locator(".m-svg").boundingBox();
      await pb.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
      for (let i = 0; i < 20; i++) await pb.mouse.wheel(0, i < 10 ? 120 : -120);
      await pb.mouse.move(box.x + 300, box.y + 300);
      await pb.mouse.down();
      for (let i = 0; i < 40; i++) await pb.mouse.move(box.x + 300 + i * 6, box.y + 300 + i * 3);
      await pb.mouse.up();
      const fps = await pb.evaluate(() => {
        cancelAnimationFrame(window.__raf);
        return (window.__frames / (performance.now() - window.__t0)) * 1000;
      });
      console.log(`Model large project: ${dims + facts} tables, ${edges} relationships, ${fps.toFixed(0)} fps while zooming/panning`);
      if (fps < 12) throw new Error(`model diagram too slow: ${fps.toFixed(1)} fps`);
      // moving one card with 100 relationships stays responsive
      const t0 = Date.now();
      const hd = await pb.locator('.mcard[data-t="f0"] .mhead').boundingBox();
      await pb.mouse.move(hd.x + 30, hd.y + 15);
      await pb.mouse.down();
      for (let i = 0; i < 30; i++) await pb.mouse.move(hd.x + 30 + i * 4, hd.y + 15 + i * 2);
      await pb.mouse.up();
      if (Date.now() - t0 > 4000) throw new Error("dragging a card on the large model is too slow");
      if (errsB.length) throw new Error(`Big model page errors: ${errsB.join("; ")}`);
    } finally {
      await stopServer(bigSrv.proc);
      fs.rmSync(bigDir, RM);
    }
  } finally {
    await stopServer(modelSrv.proc);
    fs.rmSync(mdDir, RM);
    fs.rmSync(mdSrc, RM);
  }

  // ---- Clean mode: messy CSV, suggested fixes, manual split, reorder, step preview, save, reopen ----
  const clDir = fs.mkdtempSync(path.join(os.tmpdir(), "kalq-studio-clean-"));
  fs.mkdirSync(path.join(clDir, "data"), { recursive: true });
  fs.copyFileSync(path.join(__dirname, "../fixtures/messy_sales.csv"), path.join(clDir, "data/messy_sales.csv"));
  fs.writeFileSync(path.join(clDir, "project.yaml"), "name: CleanDemo\nversion: 1\ntables:\n  - name: messy_sales\n    source:\n      path: data/messy_sales.csv\n    format: csv\n");
  const clSrv = await startServer(clDir);
  try {
    const pc = await browser.newPage({ viewport: { width: 1440, height: 900 } });
    const errsC = [];
    pc.on("pageerror", (e) => errsC.push(e.message));
    await pc.goto(clSrv.url, { waitUntil: "networkidle" });
    await pc.waitForSelector("#table-list .nav-item", { timeout: 10000 });
    const apiC = (p, init) => pc.evaluate(async ([p, init]) => {
      const { apiFetch } = await import("/js/api.js");
      return apiFetch(p, init);
    }, [p, init]);
    const stepOps = () => pc.locator("#cl-steps .cl-step[data-op]").evaluateAll((els) => els.map((e) => e.dataset.op));
    const waitSteps = (n) => pc.waitForFunction((n) => document.querySelectorAll("#cl-steps .cl-step[data-op]").length === n, n, { timeout: 15000 });
    const waitQuality = () => pc.waitForFunction(() => document.querySelectorAll(".cl-grid th .cl-q.loading").length === 0 && document.querySelectorAll(".cl-grid th .cl-q").length > 0, null, { timeout: 20000 });
    const waitFixes = (kind) => pc.waitForSelector(`#cl-fixes .cl-sugg[data-kind="${kind}"]`, { timeout: 20000 });
    const shotC = async (name) => {
      await pc.screenshot({ path: path.join(screenshotsDir, `${name}-light.png`) });
      await pc.emulateMedia({ colorScheme: "dark" });
      await pc.waitForTimeout(250);
      await pc.screenshot({ path: path.join(screenshotsDir, `${name}-dark.png`) });
      await pc.emulateMedia({ colorScheme: "light" });
      await pc.waitForTimeout(150);
    };

    // entry points: palette, toolbar button, table context menu
    await pc.keyboard.press("Control+k");
    await pc.fill(".palette-input", "clean data");
    await pc.waitForSelector(".palette-item", { timeout: 3000 });
    if (!/Clean data/.test(await pc.locator(".palette-item").first().innerText())) throw new Error("palette has no Clean data command");
    await pc.keyboard.press("Escape");
    if (!(await pc.locator("#clean-open-btn").isVisible())) throw new Error("Clean data toolbar button missing");
    await pc.locator("#table-list .nav-item", { hasText: "messy_sales" }).click({ button: "right" });
    await pc.locator("#ctx-clean").click();
    await pc.waitForSelector("#panel-clean .cl-grid tbody tr", { timeout: 15000 });
    if ((await pc.locator("#cl-title").innerText()) !== "Clean messy_sales") throw new Error("Clean title wrong");

    // quality bars under every header, colour segments, hover counts
    await waitQuality();
    const nCols = await pc.locator(".cl-grid thead th[data-col]").count();
    if (nCols !== 8 || (await pc.locator(".cl-grid th .cl-q").count()) !== 8) throw new Error("expected 8 columns with a quality bar each");
    const regionQ = pc.locator('.cl-grid th[data-col="Region"] .cl-q');
    const tip = await regionQ.getAttribute("title");
    if (!/valid/.test(tip) || !/empty/.test(tip)) throw new Error(`quality hover lacks counts: ${tip}`);
    if ((await pc.locator('.cl-grid th[data-col="Region"] .cl-q-seg.empty').count()) !== 1) throw new Error("Region should show an empty segment");
    // profile panel for the clicked column
    await pc.locator('.cl-grid th[data-col="Region"] .cl-th-name').click();
    await pc.waitForSelector("#cl-profile .cl-top-row", { timeout: 15000 });
    const prof = await pc.locator("#cl-profile").innerText();
    if (!/Distinct/.test(prof) || !/Stray whitespace/.test(prof)) throw new Error(`profile panel incomplete: ${prof}`);
    await pc.locator('.cl-grid th[data-col="Amount"] .cl-th-name').click();
    await pc.waitForSelector("#cl-profile .cl-hist", { timeout: 15000 });
    if (!/Outliers/.test(await pc.locator("#cl-profile").innerText())) throw new Error("Amount profile should list the outlier");
    await pc.locator('.cl-grid th[data-col="Order Date"] .cl-th-name').click();
    // Day-first dates are typed DATE on import (whole-file snapshot typing), so no "stored as text" issue.
    await pc.waitForFunction(() => /Distinct|Min|Max/.test(document.querySelector("#cl-profile").innerText), null, { timeout: 15000 });
    if (/Dates stored as text/.test(await pc.locator("#cl-profile").innerText())) throw new Error("Order Date should already be a DATE column");

    // suggested fixes: three one-click applies
    await pc.locator("#cl-tab-fixes").click();
    for (const kind of ["whitespace", "duplicates"]) {
      await waitFixes(kind);
      const before = (await stepOps()).length;
      await pc.locator(`#cl-fixes .cl-sugg[data-kind="${kind}"] [data-act="apply"]`).click();
      await pc.locator("#cl-tab-steps").click();
      await waitSteps(before + 1);
      await pc.locator("#cl-tab-fixes").click();
    }
    await waitFixes("near_duplicates");
    const impact = await pc.locator('#cl-fixes .cl-sugg[data-kind="near_duplicates"] .cl-impact').innerText();
    if (!/\d+ rows?/.test(impact)) throw new Error(`impact count missing: ${impact}`);
    await shotC("13-clean-fixes");
    // near-duplicate categories: review in the merge dialog, then merge
    await pc.locator('#cl-fixes .cl-sugg[data-kind="near_duplicates"] [data-act="review"]').click();
    await pc.waitForSelector("dialog.cl-merge[open]");
    const mergeText = await pc.locator("dialog.cl-merge").innerText();
    if (!/USA/.test(mergeText) || !/U\.S\./.test(mergeText)) throw new Error(`merge dialog should list USA and U.S.: ${mergeText}`);
    await shotC("13-clean-merge");
    await pc.locator('dialog.cl-merge [data-act="merge-ok"]').click();
    await pc.locator("#cl-tab-steps").click();
    await waitSteps(3);
    const ops4 = await stepOps();
    if (ops4.join() !== "trim,dedupe,standardize") throw new Error(`unexpected steps: ${ops4}`);

    // manual split of Customer into First/Last via the Columns menu, with a live preview
    await pc.locator('.cl-opbtn[data-group="Columns"]').click();
    await pc.locator('.cl-menu-item[data-clean-op="split"]').click();
    await pc.waitForSelector("dialog.cl-form[open]");
    await pc.selectOption("#clf-split-column", "Customer");
    await pc.fill("#clf-split-into", "First, Last");
    await pc.waitForSelector("dialog.cl-form .cl-mini td.chg, dialog.cl-form .cl-mini tbody tr", { timeout: 10000 });
    await pc.waitForFunction(() => /rows? (change|remain)|rows$/.test(document.querySelector("dialog.cl-form .cl-prev-count")?.textContent || ""), null, { timeout: 10000 });
    await shotC("13-clean-form");
    await pc.locator('dialog.cl-form [data-act="form-ok"]').click();
    await waitSteps(4);
    await pc.waitForSelector('.cl-grid th[data-col="First"]');
    if ((await pc.locator('.cl-grid th[data-col="Customer"]').count()) !== 0) throw new Error("Customer should be replaced by First/Last");
    if ((await pc.locator('.cl-grid th[data-col="First"].newcol').count()) !== 1) throw new Error("new column should be highlighted");

    // reorder: drag the split step to the top
    await pc.locator('#cl-steps .cl-step[data-index="3"]').dragTo(pc.locator('#cl-steps .cl-step[data-index="0"]'), { targetPosition: { x: 60, y: 3 } });
    await pc.waitForFunction(() => document.querySelector('#cl-steps .cl-step[data-index="0"]')?.dataset.op === "split", null, { timeout: 10000 });
    await waitQuality();
    // undo / redo with the keyboard
    await pc.locator("#cl-grid-wrap").focus();
    await pc.keyboard.press("Control+z");
    await pc.waitForFunction(() => document.querySelector('#cl-steps .cl-step[data-index="0"]')?.dataset.op === "trim", null, { timeout: 10000 });
    await pc.keyboard.press("Control+Shift+z");
    await pc.waitForFunction(() => document.querySelector('#cl-steps .cl-step[data-index="0"]')?.dataset.op === "split", null, { timeout: 10000 });

    // click a step to preview data as of it, with changed cells highlighted and row counts per step
    await pc.locator('#cl-steps .cl-step[data-op="trim"] .cl-step-main').click();
    await pc.waitForSelector("#cl-banner:not([hidden])", { timeout: 10000 });
    if (!/Viewing data as of step 2/.test(await pc.locator("#cl-banner").innerText())) throw new Error("banner should name the previewed step");
    await pc.waitForFunction(() => document.querySelectorAll(".cl-grid td.chg").length > 0, null, { timeout: 10000 });
    const dedupeInfo = await pc.locator('#cl-steps .cl-step[data-op="dedupe"] .cl-step-count').innerText();
    if (!/-\d+/.test(dedupeInfo)) throw new Error(`dedupe step should show removed rows: ${dedupeInfo}`);
    await shotC("13-clean-step-preview");
    await pc.locator("#cl-steps .cl-step-source .cl-step-main").click();
    await pc.waitForFunction(() => /the source/.test(document.querySelector("#cl-banner")?.textContent || ""), null, { timeout: 10000 });

    // step errors show inline at the failing step, disable/enable and delete + undo
    await pc.locator('#cl-steps .cl-step[data-op="trim"] [data-act="edit"]').click();
    await pc.waitForSelector("dialog.cl-form[open]");
    await pc.locator('dialog.cl-form [data-act="form-ok"]').click();
    await pc.locator('#cl-steps .cl-step[data-op="dedupe"] [data-act="toggle"]').click();
    await pc.waitForSelector('#cl-steps .cl-step.disabled[data-op="dedupe"]');
    await pc.locator('#cl-steps .cl-step[data-op="dedupe"] [data-act="toggle"]').click();
    await pc.waitForFunction(() => !document.querySelector('#cl-steps .cl-step.disabled'), null, { timeout: 10000 });
    const errBefore = await stepOps();
    // a step that cannot run (rename a column that no longer exists) fails inline at that step
    await pc.evaluate(async () => {
      const r = await fetch("/api/clean/preview", { method: "POST", headers: { "content-type": "application/json", "x-kalq-token": (await import("/js/api.js")).SESSION_TOKEN }, body: JSON.stringify({ source: "messy_sales", steps: [{ op: "trim", columns: ["Nope"] }] }) });
      window.__clErr = (await r.json()).data.steps[0].error;
    });
    if (!/unknown column/.test(await pc.evaluate(() => window.__clErr))) throw new Error("step error should name the unknown column");
    if (errBefore.length !== 4) throw new Error(`expected 4 steps, got ${errBefore}`);

    // save as cleaned table: before/after counts, then the table shows up with a badge
    await pc.locator("#cl-save").click();
    await pc.waitForSelector("dialog.cl-save[open]");
    if ((await pc.inputValue("#cl-save-name")) !== "messy_sales_clean") throw new Error("default cleaned-table name wrong");
    const counts = await pc.locator("dialog.cl-save .cl-counts strong").allInnerTexts();
    if (counts[0] !== "64") throw new Error(`before count should be 64, got ${counts}`);
    const afterRows = Number(counts[1].replace(/,/g, ""));
    if (!(afterRows > 40 && afterRows < 64)) throw new Error(`after count implausible: ${counts}`);
    await shotC("13-clean-save");
    await pc.locator("#cl-save-ok").click();
    await pc.waitForSelector("#table-list .nav-item:has-text('messy_sales_clean') .cleaned-tag", { timeout: 15000 });
    const desc = await apiC("/api/tables/messy_sales_clean/describe");
    if (desc.row_count !== afterRows) throw new Error(`saved row count ${desc.row_count} != ${afterRows}`);
    const types = Object.fromEntries(desc.columns.map((c) => [c.name, c.type]));
    if (types["Order Date"] !== "DATE" || types["Amount"] !== "DOUBLE" || types["First"] !== "VARCHAR" || "__rn" in types) throw new Error(`cleaned types wrong: ${JSON.stringify(types)}`);
    const cleanedRegions = await apiC("/api/query", { method: "POST", body: JSON.stringify({ sql: "SELECT count(DISTINCT Region) FROM messy_sales_clean WHERE Region = trim(Region)" }) });
    if (!(cleanedRegions.rows[0][0] >= 4)) throw new Error("Region should still hold the four regions");
    const dupCountries = await apiC("/api/query", { method: "POST", body: JSON.stringify({ sql: "SELECT count(DISTINCT Country) FILTER (WHERE Country IN ('USA', 'U.S.')) FROM messy_sales_clean" }) });
    if (dupCountries.rows[0][0] !== 1) throw new Error("USA and U.S. should be merged into one value");
    const yaml = fs.readFileSync(path.join(clDir, "project.yaml"), "utf8");
    if (!/queries:/.test(yaml) || !/messy_sales_clean/.test(yaml) || !/tables:/.test(yaml)) throw new Error(`project.yaml missing queries: ${yaml}`);

    // the cleaned table opens like any table, and can be re-opened to edit its steps
    await pc.locator("#table-list .nav-item", { hasText: "messy_sales_clean" }).click();
    await pc.waitForSelector("#panel-table.active .vgrid-row", { timeout: 15000 });
    await pc.locator("#table-list .nav-item", { hasText: "messy_sales_clean" }).click({ button: "right" });
    await pc.locator("#ctx-clean").click();
    await pc.waitForSelector("#panel-clean .cl-grid tbody tr", { timeout: 15000 });
    await waitSteps(4);
    if ((await stepOps()).join() !== "split,trim,dedupe,standardize") throw new Error(`reopened steps differ: ${await stepOps()}`);
    if (!/Editing messy_sales_clean/.test(await pc.locator("#cl-title").innerText())) throw new Error("title should say Editing");
    // delete the standardize step, then Ctrl+Z brings it back; save the edit
    await pc.locator('#cl-steps .cl-step[data-op="standardize"] [data-act="delete"]').click();
    await waitSteps(3);
    await pc.locator("#cl-grid-wrap").focus();
    await pc.keyboard.press("Control+z");
    await waitSteps(4);
    await pc.locator('#cl-steps .cl-step[data-op="standardize"] [data-act="toggle"]').click();
    await pc.waitForSelector('#cl-steps .cl-step.disabled[data-op="standardize"]');
    await pc.locator("#cl-save").click();
    await pc.waitForSelector("dialog.cl-save[open]");
    await pc.locator("#cl-save-ok").click();
    await pc.waitForSelector("dialog.cl-save", { state: "detached", timeout: 15000 });
    await pc.waitForFunction(() => /Saved messy_sales_clean/.test(document.body.innerText), null, { timeout: 10000 });
    const usCountries = await apiC("/api/query", { method: "POST", body: JSON.stringify({ sql: "SELECT count(DISTINCT Country) FILTER (WHERE Country IN ('USA', 'U.S.')) FROM messy_sales_clean" }) });
    if (usCountries.rows[0][0] !== 2) throw new Error("disabling the standardize step and saving should bring both spellings back");
    await shotC("13-clean-reopened");
    console.log("Clean mode: profile, quality bars, suggested fixes, merge dialog, split, reorder, step preview, undo, save, reopen verified");
    if (errsC.length) throw new Error(`Clean page errors: ${errsC.join("; ")}`);
  } finally {
    await stopServer(clSrv.proc);
    fs.rmSync(clDir, RM);
  }

  console.log("E2E smoke test PASSED. Screenshots saved to", screenshotsDir);
} finally {
  if (browser) await browser.close();
  if (serverProc) serverProc.kill("SIGTERM");
  fs.rmSync(tmpDir, RM);
}
