//! Offline export: per-tile, dependency-aware snapshots.
//!
//! Each tile is rendered once per combination of only the parameters and filters it actually
//! depends on (select parameters: every allowed value; filters: the same state enumeration as
//! the slicer bar). A tile using a multi parameter is rendered once with every allowed value and
//! tagged `client_multi: {param, by: "series"|"rows"}` so the client hides unselected
//! series/rows. Payload:
//! `{dashboard, params, filters, tiles: {"<page>:<tile>": {deps, states: {"<JSON deps>": tile}}},
//!   charts: {<gallery chart>: option}}`.
//! State keys are `JSON.stringify([dep values in deps order])` (filters use their exact state
//! value from `filters[].states`).
use super::{
    cross, get, observed_values, params, prepare, run_jobs, tile_param_refs, Ctx, RenderRequest,
};
use crate::{error::Result, OpError};
use kalq_core::{Dashboard, DashboardFilter, DashboardTile};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// Most snapshot states one tile may need.
pub const MAX_STATES: usize = 800;
/// Largest snapshot payload (bytes of JSON).
pub const MAX_BYTES: usize = 60 * 1024 * 1024;

/// Studio's offline renderer (`window.KalqOffline.mount(payload, rootEl)`) and its CSS.
/// Absent (CLI export) means the minimal built-in renderer is used.
#[derive(Debug, Clone, Default)]
pub struct OfflineAssets {
    pub renderer_js: Option<String>,
    pub css: Vec<String>,
}

/// Snapshot payload (see module docs).
pub type Snapshot = Value;

fn filter_states(ctx: &Ctx, name: &str, f: &DashboardFilter) -> Result<(Value, Vec<Value>)> {
    let values = observed_values(ctx, name, &f.id, false)?;
    let mut states = vec![json!([])];
    if f.kind == "list" {
        if values.len() > 8 {
            return Err(OpError::invalid(format!("offline export supports at most 8 distinct values per list slicer ('{}' has {}); narrow its source", f.id, values.len())));
        }
        for mask in 1..(1usize << values.len()) {
            states.push(json!(values
                .iter()
                .enumerate()
                .filter(|(i, _)| mask & (1 << i) != 0)
                .map(|(_, v)| v.clone())
                .collect::<Vec<_>>()))
        }
    } else if matches!(f.kind.as_str(), "range" | "date_range") {
        if values.len() > 21 {
            return Err(OpError::invalid(format!(
                "offline range export supports at most 21 observed endpoints ('{}' has {})",
                f.id,
                values.len()
            )));
        }
        for i in 0..values.len() {
            for j in i..values.len() {
                states.push(json!([values[i], values[j]]))
            }
        }
    } else {
        states.extend(values.iter().map(|v| json!([v])))
    }
    let default = match &f.default {
        Value::Array(_) => f.default.clone(),
        Value::Null => json!([]),
        v => json!([v]),
    };
    if default != json!([]) && !states.contains(&default) {
        states.push(default.clone());
    }
    let control = json!({"id":f.id,"label":if f.label.is_empty(){&f.field}else{&f.label},"kind":f.kind,"values":values,"states":states,"default":default});
    Ok((control, states))
}

/// The per-page context `filter_applies` needs, besides the tile and filter.
struct FilterScope<'a> {
    ctx: &'a Ctx,
    d: &'a Dashboard,
    catalog: &'a cross::Lazy,
    page: &'a str,
    bindings: &'a BTreeMap<String, kalq_core::ParamBinding>,
}

/// Does filter `f` change tile `t`? (in scope and resolves to a condition on its source)
fn filter_applies(
    scope: &FilterScope<'_>,
    t: &DashboardTile,
    sql: Option<&str>,
    f: &DashboardFilter,
    states: &[Value],
) -> bool {
    let FilterScope {
        ctx,
        d,
        catalog,
        page,
        bindings,
    } = *scope;
    let Some(sample) = states
        .iter()
        .find(|s| s.as_array().is_some_and(|a| !a.is_empty()))
    else {
        return false;
    };
    let mut r = RenderRequest {
        page: Some(page.to_owned()),
        ..Default::default()
    };
    for other in &d.filters {
        r.filters.insert(other.id.clone(), json!([]));
    }
    r.filters.insert(f.id.clone(), sample.clone());
    cross::plan(ctx, d, &r, t, sql, catalog, bindings).is_ok_and(|p| !p.conds.is_empty())
}

pub(super) fn payload(ctx: &Ctx, name: &str) -> Result<Snapshot> {
    let d = get(ctx, name)?;
    let resolved = params::resolve(ctx, &d)?;
    let (defaults, default_bindings) = params::bind(&resolved, &BTreeMap::new())?;
    let mut controls = vec![];
    let mut fstates: Vec<Vec<Value>> = vec![];
    for f in &d.filters {
        let (control, states) = filter_states(ctx, name, f)?;
        controls.push(control);
        fstates.push(states);
    }
    let catalog = cross::Lazy::default();
    let mut tiles = Map::new();
    let mut gallery: Vec<String> = vec![];
    let mut total = 0usize;
    for page in &d.pages {
        for t in &page.tiles {
            let refs = tile_param_refs(ctx, t);
            let used: Vec<&params::Resolved> = resolved
                .iter()
                .filter(|p| refs.contains(&p.def.id))
                .collect();
            let multi: Vec<_> = used.iter().filter(|p| p.def.is_multi()).collect();
            if multi.len() > 1 {
                return Err(OpError::invalid(format!(
                    "offline export: tile '{}:{}' uses several multi parameters ({}); use at most one per tile",
                    page.id,
                    t.id,
                    multi.iter().map(|p| p.def.id.as_str()).collect::<Vec<_>>().join(", ")
                )));
            }
            // Filters only matter for tiles that query data.
            let filter_deps: Vec<usize> = if d.filters.is_empty()
                || matches!(t.kind.as_str(), "text" | "slicer" | "gallery")
            {
                vec![]
            } else {
                let sub = super::substituted_tile(ctx, t, &default_bindings)
                    .unwrap_or_else(|_| t.substituted(&default_bindings));
                let sql = super::chart(ctx, &sub).ok().map(|source| source.sql);
                let scope = FilterScope {
                    ctx,
                    d: &d,
                    catalog: &catalog,
                    page: &page.id,
                    bindings: &default_bindings,
                };
                d.filters
                    .iter()
                    .enumerate()
                    .filter(|(i, f)| filter_applies(&scope, &sub, sql.as_deref(), f, &fstates[*i]))
                    .map(|(i, _)| i)
                    .collect()
            };
            let selects: Vec<&&params::Resolved> =
                used.iter().filter(|p| !p.def.is_multi()).collect();
            let mut deps: Vec<String> = selects.iter().map(|p| p.def.id.clone()).collect();
            deps.extend(filter_deps.iter().map(|&i| d.filters[i].id.clone()));
            let mut dims: Vec<&[Value]> = selects.iter().map(|p| p.allowed.as_slice()).collect();
            dims.extend(filter_deps.iter().map(|&i| fstates[i].as_slice()));
            let count = dims
                .iter()
                .try_fold(1usize, |a, v| a.checked_mul(v.len().max(1)))
                .unwrap_or(usize::MAX);
            if count > MAX_STATES {
                return Err(OpError::invalid(format!(
                    "offline export: tile '{}:{}' needs {count} snapshots ({}); the cap is {MAX_STATES} per tile — narrow its parameter values or filters",
                    page.id,
                    t.id,
                    deps.iter()
                        .zip(&dims)
                        .map(|(id, v)| format!("{id}: {}", v.len()))
                        .collect::<Vec<_>>()
                        .join(" × ")
                )));
            }
            let mut keys = Vec::with_capacity(count);
            let mut combos: Vec<Vec<Value>> = Vec::with_capacity(count);
            let mut jobs = Vec::with_capacity(count);
            for n in 0..count {
                let mut index = n;
                let mut combo = Vec::with_capacity(dims.len());
                for v in &dims {
                    let len = v.len().max(1);
                    combo.push(v.get(index % len).cloned().unwrap_or(Value::Null));
                    index /= len;
                }
                let mut values = defaults.clone();
                let mut bindings = default_bindings.clone();
                for (p, v) in selects.iter().zip(&combo) {
                    bindings.insert(p.def.id.clone(), p.binding(v));
                    values.insert(p.def.id.clone(), v.clone());
                }
                if let Some(m) = multi.first() {
                    let all = Value::Array(m.allowed.clone());
                    bindings.insert(m.def.id.clone(), m.binding(&all));
                    values.insert(m.def.id.clone(), all);
                }
                let mut r = RenderRequest {
                    page: Some(page.id.clone()),
                    ..Default::default()
                };
                for (k, &i) in filter_deps.iter().enumerate() {
                    r.filters
                        .insert(d.filters[i].id.clone(), combo[selects.len() + k].clone());
                }
                // The page looks a selection up by its values as they are in the payload.
                let mut key = json!(combo);
                keep_digits(&mut key);
                let key = serde_json::to_string(&key)?;
                let same = keys.iter().position(|k| *k == key);
                if same.is_some_and(|i| combos[i] != combo) {
                    return Err(OpError::invalid(format!(
                        "tile '{}': two choices are the same long number, once as text and once as a number; keep one of them",
                        t.id
                    )));
                }
                keys.push(key);
                combos.push(combo.clone());
                jobs.push(prepare(
                    ctx, &d, &r, t, &resolved, &values, &bindings, &catalog,
                ));
            }
            let rendered = run_jobs(ctx, &jobs, &d.theme)?;
            let tag = multi.first().map(|m| {
                if rendered.iter().any(|r| r.get("option").is_some()) {
                    return json!({"param":m.def.id,"by":"series"});
                }
                let mut tag = json!({"param":m.def.id,"by":"rows"});
                // The table column holding the parameter's values (all cells allowed).
                let allowed: std::collections::HashSet<String> =
                    m.allowed.iter().map(kalq_core::value_text).collect();
                if let Some(t) = rendered.iter().find_map(|r| r.get("table")) {
                    let rows = t["rows"].as_array().map(Vec::as_slice).unwrap_or(&[]);
                    let cols = t["columns"].as_array().map(Vec::as_slice).unwrap_or(&[]);
                    if let Some(c) = cols.iter().enumerate().find(|(i, _)| {
                        // At least one listed value: an all-NULL column matches nothing.
                        rows.iter().any(|r| r.get(*i).is_some_and(|v| !v.is_null()))
                            && rows.iter().all(|r| {
                                r.get(*i).is_some_and(|v| {
                                    v.is_null() || allowed.contains(&kalq_core::value_text(v))
                                })
                            })
                    }) {
                        tag["field"] = c.1.clone();
                    }
                }
                tag
            });
            let mut states = Map::new();
            for (k, mut r) in keys.into_iter().zip(rendered) {
                if let Some(g) = r.get("gallery").and_then(Value::as_array) {
                    for item in g {
                        if let Some(n) = item["name"].as_str() {
                            if !gallery.iter().any(|x| x == n) {
                                gallery.push(n.to_owned());
                            }
                        }
                    }
                }
                if let Some(tag) = &tag {
                    r["client_multi"] = tag.clone();
                    // Every allowed value is plotted; the row table (several times the size of
                    // the option) is only kept when a click needs to look fields up in it.
                    if tag["by"] == "series" && r.get("on_click").is_none() {
                        if let Value::Object(o) = &mut r {
                            o.remove("table");
                        }
                    }
                }
                total += serde_json::to_vec(&r)?.len() + k.len();
                if total > MAX_BYTES {
                    return Err(OpError::invalid(format!(
                        "offline export exceeds the {} MB cap at tile '{}:{}'; reduce its parameter values or data",
                        MAX_BYTES / (1024 * 1024),
                        page.id,
                        t.id
                    )));
                }
                states.insert(k, r);
            }
            let mut entry = json!({"deps":deps,"states":states});
            if let Some(tag) = tag {
                entry["client_multi"] = tag;
            }
            tiles.insert(format!("{}:{}", page.id, t.id), entry);
        }
    }
    // Gallery charts render through the tile pipeline (default parameter values), in parallel.
    let jobs: Vec<_> = gallery
        .iter()
        .map(|n| {
            let t = DashboardTile {
                id: n.clone(),
                kind: "chart".into(),
                chart: Some(n.clone()),
                ..Default::default()
            };
            prepare(
                ctx,
                &d,
                &RenderRequest::default(),
                &t,
                &resolved,
                &defaults,
                &default_bindings,
                &catalog,
            )
        })
        .collect();
    let mut charts = Map::new();
    let mut chart_warnings = Map::new();
    for (n, mut r) in gallery.into_iter().zip(run_jobs(ctx, &jobs, &d.theme)?) {
        let option = r.get_mut("option").map(Value::take).unwrap_or(Value::Null);
        total += serde_json::to_vec(&option)?.len();
        if total > MAX_BYTES {
            return Err(OpError::invalid(format!(
                "offline export exceeds the {} MB cap while adding gallery chart '{n}'",
                MAX_BYTES / (1024 * 1024)
            )));
        }
        if let Some(w) = r.get_mut("warnings").map(Value::take) {
            chart_warnings.insert(n.clone(), w);
        }
        charts.insert(n, option);
    }
    Ok(json!({
        "dashboard": d,
        "params": params::describe(&resolved),
        "filters": controls,
        "tiles": tiles,
        "charts": charts,
        "chart_warnings": chart_warnings,
    }))
}

/// Does the payload use ECharts GL (3D / globe / GL series)?
fn needs_gl(json: &str) -> bool {
    const COMPONENTS: [&str; 4] = ["\"grid3D\":", "\"globe\":", "\"geo3D\":", "\"mapbox3D\":"];
    const SERIES: [&str; 11] = [
        "scatter3D",
        "bar3D",
        "line3D",
        "lines3D",
        "surface",
        "map3D",
        "polygons3D",
        "scatterGL",
        "linesGL",
        "graphGL",
        "flowGL",
    ];
    COMPONENTS.iter().any(|c| json.contains(c))
        || SERIES
            .iter()
            .any(|s| json.contains(&format!("\"type\":\"{s}\"")))
}

pub(super) fn export(ctx: &Ctx, name: &str, assets: &OfflineAssets) -> Result<String> {
    let mut payload = payload(ctx, name)?;
    keep_digits(&mut payload);
    let raw = serde_json::to_string(&payload)?;
    if raw.len() > MAX_BYTES {
        return Err(OpError::invalid(format!(
            "offline snapshot data exceeds the {} MB cap",
            MAX_BYTES / (1024 * 1024)
        )));
    }
    let gl = needs_gl(&raw);
    drop(raw);
    let data = kalq_viz::html::to_safe_script_json(&payload);
    let title = kalq_viz::escape_html(payload["dashboard"]["title"].as_str().unwrap_or(name));
    let mut html = String::with_capacity(data.len() + kalq_viz::ECHARTS_JS.len() + 64 * 1024);
    html.push_str("<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>");
    html.push_str(&title);
    html.push_str("</title><style>");
    if assets.renderer_js.is_some() {
        for css in &assets.css {
            html.push_str(&css.replace("</", "<\\/"));
            html.push('\n');
        }
    } else {
        html.push_str(FALLBACK_CSS);
    }
    html.push_str("</style></head><body><div id=\"kalq-root\"></div><script>");
    html.push_str(kalq_viz::ECHARTS_JS);
    html.push_str("</script>");
    if gl {
        html.push_str("<script>");
        html.push_str(kalq_viz::ECHARTS_GL_JS);
        html.push_str("</script>");
    }
    html.push_str("<script>");
    match &assets.renderer_js {
        Some(js) => html.push_str(&escape_script_close(js)),
        None => html.push_str(FALLBACK_JS),
    }
    html.push_str("</script><script>const payload=");
    html.push_str(&data);
    html.push_str(";\nwindow.KalqOffline.mount(payload,document.getElementById('kalq-root'));</script></body></html>");
    Ok(html)
}

/// JavaScript rounds whole numbers beyond 2^53: outside charts and KPI amounts they
/// travel as text.
fn keep_digits(v: &mut serde_json::Value) {
    use serde_json::Value;
    match v {
        Value::Number(n) => {
            let long = n.as_i64().map(i64::unsigned_abs).or_else(|| n.as_u64());
            if long.is_some_and(|x| x > 9_007_199_254_740_991) {
                *v = Value::String(n.to_string());
            }
        }
        Value::Array(a) => a.iter_mut().for_each(keep_digits),
        Value::Object(o) => o
            .iter_mut()
            .filter(|(k, x)| match k.as_str() {
                // A parameter may have these names too: then it is no object.
                "option" | "charts" => !x.is_object(),
                "kpi" => x.get("spark").is_none(),
                _ => true,
            })
            .for_each(|(_, x)| keep_digits(x)),
        _ => {}
    }
}

/// `</script` in any letter case becomes `<\/script`, so embedded JS cannot end its element.
fn escape_script_close(js: &str) -> String {
    let lower = js.to_ascii_lowercase();
    let mut out = String::with_capacity(js.len());
    let mut last = 0;
    for (i, _) in lower.match_indices("</script") {
        out.push_str(&js[last..i]);
        out.push_str("<\\/");
        last = i + 2;
    }
    out.push_str(&js[last..]);
    out
}

const FALLBACK_CSS: &str = "body{font:14px system-ui,sans-serif;margin:24px;background:#f1f5f9;color:#0f172a}header{display:flex;gap:12px;align-items:center;flex-wrap:wrap;margin-bottom:12px}main{display:grid;gap:12px;grid-auto-rows:80px}article{background:#fff;padding:12px;overflow:auto;border-radius:8px}.chart{width:100%;height:90%}select{max-width:240px}table{border-collapse:collapse}td,th{padding:2px 8px;border-bottom:1px solid #e2e8f0;text-align:left}ol{margin:4px 0;padding-left:20px}.warn{margin:4px 0;color:#8f5200;font-size:12px}";

/// Minimal offline renderer used when Studio's `dash-offline.js` is not available.
const FALLBACK_JS: &str = r#"window.KalqOffline={mount(payload,root){
const {dashboard,params,filters,tiles,charts}=payload;const chartWarnings=payload.chart_warnings||{};const warn=(el,list)=>(list||[]).forEach(w=>{const p=document.createElement('p');p.setAttribute('role','status');p.className='warn';p.textContent='⚠ '+w;el.append(p)});let charts_=[];const state={};
params.forEach(p=>state[p.id]=p.default);filters.forEach(f=>state[f.id]=f.default);
const visible=dashboard.pages.filter(p=>!p.hidden);let current=(visible[0]||dashboard.pages[0]||{}).id,back=[];
const bar=document.createElement('header');const grid=document.createElement('main');root.append(bar,grid);
const same=(a,b)=>JSON.stringify(a)===JSON.stringify(b);
const keyOf=(entry)=>JSON.stringify(entry.deps.map(id=>state[id]));
function setParam(id,v){const p=params.find(p=>p.id===id);if(!p)return;state[id]=p.kind==='multi'?(Array.isArray(v)?v:[v]).slice(0,p.max||1e9):v;controls();draw()}
function controls(){bar.replaceChildren();const page=document.createElement('select');visible.forEach(p=>{const o=new Option(p.title||p.id,p.id);o.selected=p.id===current;page.add(o)});
page.addEventListener('change',()=>{current=page.value;draw()});bar.append(page);
params.forEach(p=>{const label=document.createElement('label');label.textContent=p.label+' ';const s=document.createElement('select');s.multiple=p.kind==='multi';
const choices=p.options?p.options.map(o=>[o.label,o.value]):p.values.map(v=>[String(v),v]);
choices.forEach(([l,v],j)=>{const o=new Option(l,j);o.selected=p.kind==='multi'?(state[p.id]||[]).some(x=>same(x,v)):same(state[p.id],v);s.add(o)});
s.addEventListener('change',()=>{const picked=Array.from(s.selectedOptions).map(o=>choices[Number(o.value)][1]);state[p.id]=p.kind==='multi'?picked.slice(0,p.max||1e9):choices[Number(s.value)][1];draw()});label.append(s);bar.append(label)});
filters.forEach(f=>{const label=document.createElement('label');label.textContent=f.label+' ';const s=document.createElement('select');
if(f.kind==='list'){s.multiple=true;f.values.forEach((v,j)=>{const o=new Option(String(v),j);o.selected=(state[f.id]||[]).some(x=>same(x,v));s.add(o)})}
else f.states.forEach((v,j)=>{const o=new Option(j===0?'All':v.join(' – '),j);o.selected=same(v,state[f.id]);s.add(o)});
s.addEventListener('change',()=>{if(f.kind==='list'){const picked=Array.from(s.selectedOptions).map(o=>Number(o.value));state[f.id]=f.values.filter((_,j)=>picked.includes(j))}else state[f.id]=f.states[Number(s.value)];draw()});label.append(s);bar.append(label)});
if(back.length){const b=document.createElement('button');b.textContent='← Back';b.addEventListener('click',()=>{current=back.pop();controls();draw()});bar.append(b)}}
function click(t,datum){const c=t.on_click;if(!c)return;let v=c.value;if(c.from)v=c.from==='name'?datum.name:datum[c.from];if(c.set!==undefined&&v!==undefined)state[c.set]=params.find(p=>p.id===c.set)?.kind==='multi'?[v]:v;if(c.drill){back.push(current);current=c.drill}controls();draw()}
function onlyChosen(r,cm){if(!cm)return r;const chosen=(state[cm.param]||[]).map(String);r=JSON.parse(JSON.stringify(r));
if(r.option&&Array.isArray(r.option.series)){r.option.series=r.option.series.filter(s=>chosen.includes(String(s.name)));if(r.option.legend&&r.option.legend.data)r.option.legend.data=r.option.legend.data.filter(n=>chosen.includes(String(n&&n.name||n)))}
if(r.table)r.table.rows=r.table.rows.filter(row=>row.some(v=>chosen.includes(String(v))));if(r.rank)r.rank.rows=r.rank.rows.filter(x=>chosen.includes(String(x.label)));return r}
function draw(){charts_.forEach(c=>c.dispose());charts_=[];grid.replaceChildren();const p=dashboard.pages.find(p=>p.id===current);if(!p)return;grid.style.gridTemplateColumns='repeat('+(p.columns||12)+', minmax(0,1fr))';
p.tiles.forEach(t=>{const entry=tiles[p.id+':'+t.id];const card=document.createElement('article');card.style.gridColumn=((t.x||0)+1)+' / span '+(t.w||6);card.style.gridRow=((t.y||0)+1)+' / span '+(t.h||3);grid.append(card);
let r=entry&&entry.states[keyOf(entry)];const title=document.createElement('strong');title.textContent=(r&&r.title)||t.title||'';card.append(title);
if(!r){card.append(document.createTextNode('No snapshot for this selection'));return}r=onlyChosen(r,r.client_multi);warn(card,r.warnings);
if(r.error){card.append(document.createTextNode(r.error));return}
if(r.option){const el=document.createElement('div');el.className='chart';card.append(el);const dark=dashboard.theme==='dark'||(dashboard.theme==='auto'&&window.matchMedia&&matchMedia('(prefers-color-scheme: dark)').matches);const c=echarts.init(el,dark?'dark':null);c.setOption(r.option);if(c.on)c.on('click',e=>{const row=r.table&&r.table.rows&&r.table.columns?r.table.rows.find(x=>x.includes(e.name)):null;const datum={name:e.name};if(row)r.table.columns.forEach((k,i)=>datum[k]=row[i]);click(r,datum)});charts_.push(c)}
else if(r.kpi){const el=document.createElement('h2');const f=r.format||{};el.textContent=(f.prefix||'')+(r.kpi.value==null?'—':Number(r.kpi.value).toLocaleString(undefined,{maximumFractionDigits:f.decimals??2}))+(f.suffix||'');card.append(el);if(r.on_click)card.addEventListener('click',()=>click(r,{}));}
else if(r.rank){const ol=document.createElement('ol');r.rank.rows.forEach(x=>{const li=document.createElement('li');li.textContent=x.label+' — '+(x.value==null?'—':Number(x.value).toLocaleString());li.addEventListener('click',()=>click(r,Object.assign({name:x.label},x)));ol.append(li)});card.append(ol)}
else if(r.gallery){r.gallery.forEach(g=>{const h=document.createElement('p');h.textContent=(g.group?g.group+' · ':'')+(g.title||g.name);card.append(h);warn(card,chartWarnings[g.name]);if(charts[g.name]){const el=document.createElement('div');el.style.height='260px';card.append(el);const c=echarts.init(el);c.setOption(charts[g.name]);charts_.push(c)}})}
else if(r.table){const table=document.createElement('table');[r.table.columns,...r.table.rows].forEach(row=>{const tr=document.createElement('tr');row.forEach(v=>{const td=document.createElement('td');td.textContent=v==null?'':v;tr.append(td)});table.append(tr)});card.append(table)}
else if(t.kind==='slicer'){card.append(document.createTextNode('Use '+t.filter+' in the filter bar'))}
else{const text=document.createElement('p');text.textContent=r.markdown||'';card.append(text)}})}
controls();window.addEventListener('resize',()=>charts_.forEach(c=>c.resize()));draw()}};"#;

#[cfg(test)]
mod tests {
    #[test]
    fn script_close_escaped_in_any_case() {
        assert_eq!(
            super::escape_script_close("a</script>b</SCRIPT>c</ScRiPt d</div>"),
            "a<\\/script>b<\\/SCRIPT>c<\\/ScRiPt d</div>"
        );
    }
}
