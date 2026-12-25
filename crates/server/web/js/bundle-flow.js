// Bundle download with the outside-files offer (decided 2026-12-15): a table that reads
// a file outside the project is never bundled in place. When the server refuses with
// `outside_sources`, ask the user; only on yes ask the server to copy those files into the
// project's data folder and bundle the copies. No DOM access here (unit-tested in node).

/**
 * @param {{download: (path: string, options: object) => Promise<unknown>,
 *          confirm: (message: string) => boolean | Promise<boolean>}} io
 * @returns {Promise<"downloaded" | "copied" | "declined">}
 */
export async function downloadBundle({ download, confirm }) {
  try {
    await download("/api/bundle", { method: "GET" });
    return "downloaded";
  } catch (err) {
    if (err?.code !== "outside_sources") throw err;
    const ok = await confirm(
      `${err.message}\n\nCopy these files into the project's data folder and bundle the copies? ` +
        "The tables will then read the copies; the original files are not changed.",
    );
    if (!ok) return "declined";
    await download("/api/bundle", {
      method: "POST",
      body: JSON.stringify({ copy_outside: true }),
    });
    return "copied";
  }
}
