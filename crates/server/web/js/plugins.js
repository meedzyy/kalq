// Plugin manager: stage the exact selected files, review permissions, then explicitly install.
import { apiFetch, toast } from './api.js';

function element(tag, text, parent, attrs = {}) {
  const node = document.createElement(tag);
  if (text !== null) node.textContent = text;
  Object.assign(node, attrs);
  parent?.append(node);
  return node;
}
function button(text, parent, action) {
  const b = element('button', text, parent, { type: 'button', className: 'btn btn-secondary' });
  b.addEventListener('click', () => Promise.resolve().then(action).catch(e => toast(e.message, 'error')));
  return b;
}
/** Validate a picked folder: plugin.toml and plugin.wasm/.wat must sit directly in it. */
function checkFolder(fileList) {
  const all = Array.from(fileList || []);
  if (!all.length) return { ok: false, message: 'No folder selected. Choose a folder that contains plugin.toml and plugin.wasm or plugin.wat.' };
  const rel = f => (f.webkitRelativePath || f.name).split('/');
  const folder = rel(all[0])[0];
  const direct = all.filter(f => rel(f).length <= 2 && ['plugin.toml', 'plugin.wasm', 'plugin.wat'].includes(f.name));
  const hasToml = direct.some(f => f.name === 'plugin.toml');
  const hasCode = direct.some(f => /^plugin\.(wasm|wat)$/.test(f.name));
  if (hasToml && hasCode) {
    const names = direct.map(f => f.name).sort().join(' and ');
    return { ok: true, folder, files: direct, message: `"${folder}" looks like a plugin folder (${names}). Choose Review plugin folder to continue.` };
  }
  const nested = all.find(f => rel(f).length > 2 && f.name === 'plugin.toml');
  const hint = nested ? ` A plugin.toml was found inside "${rel(nested).slice(0, -1).join('/')}"; select that folder instead.` : '';
  const missing = [!hasToml && 'plugin.toml', !hasCode && 'plugin.wasm or plugin.wat'].filter(Boolean).join(' and ');
  return { ok: false, folder, message: `"${folder}" is not a plugin folder: ${missing} not found directly inside it (${all.length} file${all.length === 1 ? '' : 's'} selected).${hint}` };
}
function dialog(title) {
  const d = element('dialog', null, document.body);
  d.style.cssText = 'width:min(850px,90vw);max-height:85vh;overflow:auto;padding:24px;background:Canvas;color:CanvasText;border:1px solid GrayText;border-radius:12px';
  element('h2', title, d);
  d.addEventListener('close', () => d.remove());
  button('Close', d, () => d.close());
  d.showModal();
  return d;
}
/** Representative values for a signature: the first f64 is an amount, other f64s are rates, i64s are counts. */
function sampleArgs(f) {
  let amount = true;
  return f.args.map(t => {
    if (/^(i|u)\d+$/.test(t)) return '3';
    if (/^f\d+$/.test(t)) { const v = amount ? '100.0' : '0.05'; amount = false; return v; }
    return "'text'";
  });
}
/**
 * SQL and formula examples for one plugin function. A plugin-authored example (from plugin.toml, returned by
 * the API) is shown as written. The API fills in a placeholder call (every f64 as 0.05) when the author gave
 * none; that misleads (an "amount" of 0.05), so it is replaced by values that fit the signature.
 */
function functionExamples(f) {
  const placeholder = `SELECT ${f.name}(${f.args.map(t => /^(i|u)\d+$/.test(t) ? '3' : '0.05').join(', ')})`;
  const authored = f.example && f.example.trim() !== placeholder ? f.example.trim().replace(/;+$/, '') : null;
  const sql = authored || `SELECT ${f.name}(${sampleArgs(f).join(', ')}) AS result`;
  const call = new RegExp(`${f.name}\\s*\\((.*)\\)`, 'is').exec(sql);
  return { sql, formula: `=${f.name}(${call ? call[1] : sampleArgs(f).join(', ')})` };
}
function signature(f) { return `${f.name}(${f.args.join(', ')}) → ${f.returns}`; }
function permissions(p) {
  return [
    ...(p.fs_read || []).map(v => ({ label: `Read files in ${v}`, risk: 'Medium — may access private data' })),
    ...(p.fs_write || []).map(v => ({ label: `Write files in ${v}`, risk: 'High — may change or delete data' })),
    ...(p.env || []).map(v => ({ label: `Read environment variable ${v}`, risk: 'High — may expose secrets' })),
    ...(p.net ? [{ label: 'Access the network', risk: 'High — unsupported; installation will be rejected' }] : []),
  ];
}
function metadata(p, parent) {
  element('h3', `${p.name} ${p.version} · ${p.licence}`, parent);
  element('p', p.description, parent);
  element('p', p.enabled ? 'Enabled' : 'Disabled', parent);
  const grants = permissions(p.permissions);
  element('p', grants.length ? 'Requested permissions:' : 'Permissions: none (no files, environment or network)', parent);
  for (const g of grants) element('p', `${g.label} — ${g.risk}`, parent);
  element('h4', 'Function catalog', parent);
  for (const f of p.functions) {
    element('code', signature(f), parent);
    element('p', `${f.description}. Processes numeric columns in batches. NULL inputs return NULL.`, parent);
    const ex = functionExamples(f);
    element('pre', `${ex.sql};\n${ex.formula}`, parent);
  }
}

export function mountPlugins(mount) {
  button('Plugins', mount, async () => {
    const d = dialog('Plugins');
    element('p', 'Install trusted WebAssembly functions for SQL and formulas. Changes take effect immediately.', d);
    const input = element('input', null, d, { type: 'file', multiple: true, id: 'plugin-folder' });
    input.setAttribute('webkitdirectory', '');
    input.setAttribute('aria-label', 'Plugin folder');
    const status = element('p', null, d, { id: 'plugin-folder-status' });
    status.setAttribute('role', 'status');
    status.setAttribute('aria-live', 'polite');
    const say = (text, bad) => {
      status.textContent = text;
      status.dataset.state = bad ? 'error' : 'ok';
      status.className = bad ? 'pill error' : 'muted';
      status.setAttribute('role', bad ? 'alert' : 'status');
      status.hidden = !text;
    };
    say('', false);
    input.addEventListener('change', () => { const r = checkFolder(input.files); say(r.message, !r.ok); });
    button('Review plugin folder', d, async () => {
      const checked = checkFolder(input.files);
      say(checked.message, !checked.ok);
      if (!checked.ok) return;
      const files = checked.files;
      const form = () => { const data = new FormData(); for (const f of files) data.append('file', f, f.name); return data; };
      const review = form(); review.append('review', 'true');
      let p;
      try {
        p = await apiFetch('/api/plugins/install', { method: 'POST', body: review });
      } catch (e) {
        say(`"${checked.folder}" was rejected: ${e.message}`, true);
        return;
      }
      say(`Reviewing ${p.name} ${p.version} from "${checked.folder}".`, false);
      const consent = dialog('Review plugin permissions');
      metadata(p, consent);
      element('p', 'Only install code you trust. Files and environment access can expose sensitive data. No permission is granted until you select each request and press Install.', consent);
      const checks = [];
      // Even permission-free plugins require an explicit trust acknowledgement.
      const grants = permissions(p.permissions);
      grants.push({ label: `I trust plugin ${p.name} and approve installation`, risk: 'Runs sandboxed code on this machine' });
      for (const g of grants) {
        const label = element('label', null, consent); label.style.display = 'block';
        const check = element('input', null, label, { type: 'checkbox' });
        label.append(document.createTextNode(` ${g.label} (${g.risk})`)); checks.push(check);
      }
      const install = button('Install', consent, async () => {
        if (!checks.every(c => c.checked)) throw new Error('Approve every requested permission before Install.');
        install.disabled = true;
        try {
          const data = form(); data.append('consent', 'true');
          await apiFetch('/api/plugins/install', { method: 'POST', body: data });
          consent.close(); await refresh(); toast(`Installed ${p.name}; SQL and formulas are ready`);
        } finally { install.disabled = false; }
      });
      install.disabled = true;
      checks.forEach(c => c.addEventListener('change', () => { install.disabled = !checks.every(v => v.checked); }));
    });
    button('Create a plugin', d, async () => {
      const help = dialog('Create a plugin');
      element('p', 'Run kalq plugin new NAME to create plugin.toml, a vectorised plugin.wat example and README. Install with kalq plugin install NAME. ABI v1 passes whole numeric columns in contiguous memory; export memory, kalq_alloc, kalq_free and fn_NAME. Permissions default to none; network is unsupported.', help);
      const docs = await apiFetch('/api/plugins/help');
      for (const [title, content] of [['Plugin guide', docs.guide], ['ABI reference', docs.abi]]) {
        const details = element('details', null, help); element('summary', title, details);
        const pre = element('pre', content, details); pre.style.whiteSpace = 'pre-wrap';
      }
    });
    const list = element('div', null, d, { id: 'plugin-list' });
    async function refresh() {
      const plugins = await apiFetch('/api/plugins');
      list.replaceChildren();
      if (!plugins.length) element('p', 'No plugins installed. Select a plugin folder to begin.', list);
      for (const p of plugins) {
        const card = element('section', null, list); metadata(p, card);
        button(p.enabled ? `Disable ${p.name}` : `Enable ${p.name}`, card, async () => {
          await apiFetch(`/api/plugins/${encodeURIComponent(p.name)}/enabled`, { method: 'POST', body: JSON.stringify({ enabled: !p.enabled }) });
          await refresh();
        });
        button(`Uninstall ${p.name}`, card, async () => {
          // Refresh dependency information immediately before asking for confirmation.
          const current = (await apiFetch('/api/plugins')).find(v => v.name === p.name);
          const confirm = dialog(`Uninstall ${p.name}?`);
          element('p', 'The plugin functions will become unavailable immediately. Saved definitions are preserved.', confirm);
          element('p', 'Saved calculated columns and charts using these functions:', confirm);
          for (const dep of current?.dependencies || []) element('p', dep, confirm);
          if (!current?.dependencies?.length) element('p', 'No saved dependencies found.', confirm);
          button('Confirm uninstall', confirm, async () => {
            await apiFetch(`/api/plugins/${encodeURIComponent(p.name)}`, { method: 'DELETE' });
            confirm.close(); await refresh();
          });
        });
      }
    }
    await refresh();
  });
}
