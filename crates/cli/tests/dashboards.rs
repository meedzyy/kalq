use kalq_cli::ops::{self, dashboards::*};
use kalq_engine::EngineConfig;
use serde_json::json;
#[test]
fn filters_kpi_and_errors() {
    let tmp = tempfile::tempdir().unwrap();
    ops::init(tmp.path(), Some("test")).unwrap();
    let ctx = ops::Ctx::open(tmp.path(), &EngineConfig::default(), false).unwrap();
    ctx.engine.exec("CREATE TABLE panel AS SELECT * FROM (VALUES ('O''Brien',2023,10),('O''Brien',2024,15),('x',2024,100)) t(country,year,v)").unwrap();
    let d=kalq_core::Dashboard::from_yaml("name: demo\nfilters:\n- id: c\n  field: country\n  kind: list\npages:\n- id: main\n  tiles:\n  - id: k\n    kind: kpi\n    sql: SELECT year,sum(v) v FROM panel GROUP BY year ORDER BY year\n  - id: bad\n    kind: table\n    sql: DROP TABLE panel\n").unwrap();
    put(&ctx, "demo", &d).unwrap();
    assert_eq!(list(&ctx).unwrap().len(), 1);
    let r = render(
        &ctx,
        "demo",
        &RenderRequest {
            filters: serde_json::from_value(json!({"c":["O'Brien"]})).unwrap(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(r["tiles"][0]["kpi"]["value"], 15.0, "{r}");
    assert_eq!(r["tiles"][0]["kpi"]["delta"], 5.0);
    assert!(r["tiles"][1]["error"].is_string());
    let r = render(
        &ctx,
        "demo",
        &serde_json::from_value(json!({"filters":{"c":["x'); DROP TABLE panel; --"]}})).unwrap(),
    )
    .unwrap();
    assert!(r["tiles"][0]["kpi"]["value"].is_null());
    assert_eq!(
        ctx.engine.query("SELECT count(*) FROM panel").unwrap().rows[0][0],
        3
    );
    delete(&ctx, "demo").unwrap();
    assert!(list(&ctx).unwrap().is_empty());
}
#[test]
fn offline_export_and_benchmark() {
    let tmp = tempfile::tempdir().unwrap();
    ops::init(tmp.path(), Some("bench")).unwrap();
    let ctx = ops::Ctx::open(tmp.path(), &EngineConfig::default(), false).unwrap();
    ctx.engine.exec("CREATE TABLE panel AS SELECT i%2 country, 2000+i%25 AS year, i::DOUBLE v FROM range(1000000) t(i)").unwrap();
    let mut d=kalq_core::Dashboard::from_yaml("name: bench\nfilters:\n- id: c\n  field: country\n  kind: single\n  source: SELECT DISTINCT country FROM panel ORDER BY 1\npages:\n- id: main\n  tiles: []\n").unwrap();
    for i in 0..12 {
        d.pages[0].tiles.push(kalq_core::DashboardTile {
            id: format!("t{i}"),
            kind: "kpi".into(),
            sql: Some("SELECT year,sum(v) v FROM panel GROUP BY year ORDER BY year".into()),
            ..Default::default()
        });
    }
    put(&ctx, "bench", &d).unwrap();
    render(&ctx, "bench", &Default::default()).unwrap();
    let start = std::time::Instant::now();
    let r = render(&ctx, "bench", &Default::default()).unwrap();
    let ms = start.elapsed().as_secs_f64() * 1000.;
    println!("dashboard 12 tiles / 1M rows warm: {ms:.2} ms");
    assert!(
        r["tiles"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["error"].is_null()),
        "{r}"
    );
    let filtered: RenderRequest = serde_json::from_value(json!({"filters":{"c":[0]}})).unwrap();
    render(&ctx, "bench", &filtered).unwrap();
    let start = std::time::Instant::now();
    let filtered_result = render(&ctx, "bench", &filtered).unwrap();
    println!(
        "dashboard 12 tiles / 1M rows filtered warm: {:.2} ms",
        start.elapsed().as_secs_f64() * 1000.
    );
    assert!(
        filtered_result["tiles"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["error"].is_null()),
        "{filtered_result}"
    );
    let html = export(&ctx, "bench").unwrap();
    assert!(html.contains("addEventListener('change'"));
    assert!(html.contains("\"states\"") && html.contains("KalqOffline.mount"));
    assert!(html.contains("echarts.registerMap('world'"));
}
#[test]
fn dashboard_cli_commands() {
    for command in [
        vec!["dashboard", "list"],
        vec!["dashboard", "show", "demo"],
        vec!["dashboard", "render", "demo"],
        vec!["dashboard", "export", "demo", "--out", "demo.html"],
    ] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_kalq"))
            .args(command)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !stderr.contains("unexpected argument") && !stderr.contains("unrecognized subcommand"),
            "{stderr}"
        );
    }
}
#[test]
fn source_filters_ranges_scope_cross_and_values() {
    let tmp = tempfile::tempdir().unwrap();
    ops::init(tmp.path(), None).unwrap();
    let ctx = ops::Ctx::open(tmp.path(), &EngineConfig::default(), false).unwrap();
    ctx.engine.exec("CREATE TABLE panel AS SELECT * FROM (VALUES ('A',2023,10),('B',2024,20),('A',2024,30)) t(country,year,v)").unwrap();
    let d=kalq_core::Dashboard::from_yaml("name: scoped\nfilters:\n- id: c\n  field: COUNTRY\n  kind: list\n  scope: [a]\n- id: y\n  field: year\n  kind: range\n  default: [2024,2024]\n- id: v\n  field: v\n  kind: range\n  default: [15,100]\npages:\n- id: main\n  tiles:\n  - id: a\n    kind: kpi\n    sql: SELECT sum(v) v FROM panel\n  - id: b\n    kind: kpi\n    sql: SELECT sum(v) v FROM panel\n").unwrap();
    put(&ctx, "scoped", &d).unwrap();
    assert_eq!(
        filter_values(&ctx, "scoped", "c").unwrap(),
        vec![json!("A"), json!("B")]
    );
    let r = render(
        &ctx,
        "scoped",
        &serde_json::from_value(json!({"filters":{"c":["A"],"v":[15,40]}})).unwrap(),
    )
    .unwrap();
    assert_eq!(r["tiles"][0]["kpi"]["value"], 30.0, "{r}");
    assert_eq!(r["tiles"][1]["kpi"]["value"], 50.0, "{r}");
    let r = render(
        &ctx,
        "scoped",
        &serde_json::from_value(json!({"cross":[{"field":"country","values":["B"]}]})).unwrap(),
    )
    .unwrap();
    assert_eq!(r["tiles"][0]["kpi"]["value"], 20.0, "{r}");
}
#[test]
fn qualified_sources_and_chart_aggregation() {
    let tmp = tempfile::tempdir().unwrap();
    ops::init(tmp.path(), None).unwrap();
    let ctx = ops::Ctx::open(tmp.path(), &EngineConfig::default(), false).unwrap();
    ctx.engine.exec("CREATE SCHEMA data; CREATE TABLE data.panel AS SELECT * FROM (VALUES ('A',10),('B',20),('A',30)) t(country,v)").unwrap();
    let d=kalq_core::Dashboard::from_yaml("name: qualified\nfilters:\n- id: c\n  field: country\n  kind: list\npages:\n- id: main\n  tiles:\n  - id: a\n    kind: kpi\n    sql: SELECT sum(v) v FROM data.panel\n  - id: b\n    kind: chart\n    spec:\n      mark: bar\n      source: {sql: 'SELECT * FROM data.panel'}\n      encoding:\n        x: {field: country}\n        y: {field: v, aggregate: sum}\n").unwrap();
    put(&ctx, "qualified", &d).unwrap();
    let r = render(
        &ctx,
        "qualified",
        &serde_json::from_value(json!({"filters":{"c":["A"]}})).unwrap(),
    )
    .unwrap();
    assert_eq!(r["tiles"][0]["kpi"]["value"], 40.0, "{r}");
    assert_eq!(
        r["tiles"][1]["option"]["series"][0]["data"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}
/// Runs the exported page's own scripts (built-in renderer + payload + mount) in node against a
/// tiny DOM stub, then runs `verify`.
fn run_offline_page(dir: &std::path::Path, html: &str, verify: &str) {
    let scripts: Vec<&str> = html
        .split("<script>")
        .skip(1)
        .filter_map(|s| s.split("</script>").next())
        .filter(|s| s.contains("window.KalqOffline"))
        .collect();
    assert_eq!(scripts.len(), 2, "renderer + payload/mount scripts");
    let harness = r#"
class Element {
 constructor(tag){this.tag=tag;this.children=[];this.options=[];this.style={};this.handlers={};this.value='';this.textContent='';}
 append(...items){this.children.push(...items);}
 add(o){this.options.push(o);if(this.options.length===1||o.selected)this.value=o.value;}
 get selectedOptions(){return this.options.filter(o=>o.selected);}
 addEventListener(name,fn){this.handlers[name]=fn;}
 replaceChildren(){this.children=[];}
}
global.Option=class {constructor(text,value){this.text=text;this.value=String(value);this.selected=false;}};
const root=new Element('div');
global.document={getElementById:()=>root,createElement:tag=>new Element(tag),createTextNode:text=>({textContent:text})};
global.window=global;global.addEventListener=()=>{};global.echarts={init:()=>({setOption(){},dispose(){},resize(){}})};
"#;
    let js = dir.join("offline-test.js");
    std::fs::write(
        &js,
        format!("{harness}\n{}\n{}\n{verify}", scripts[0], scripts[1]),
    )
    .unwrap();
    let out = std::process::Command::new("node")
        .arg(&js)
        .output()
        .unwrap();
    std::fs::remove_file(&js).ok();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
#[test]
fn offline_slicer_executes_in_javascript() {
    let tmp = tempfile::tempdir().unwrap();
    ops::init(tmp.path(), None).unwrap();
    let ctx = ops::Ctx::open(tmp.path(), &EngineConfig::default(), false).unwrap();
    ctx.engine
        .exec("CREATE TABLE panel AS SELECT * FROM (VALUES ('A',10),('B',20)) t(country,v)")
        .unwrap();
    let d=kalq_core::Dashboard::from_yaml("name: offline\nfilters:\n- id: c\n  field: country\n  kind: list\n  source: SELECT DISTINCT country FROM panel ORDER BY 1\nparameters:\n- {id: k, kind: select, values: [1, 2], default: 1}\npages:\n- id: main\n  tiles:\n  - id: k\n    kind: kpi\n    sql: SELECT {{k}} * sum(v) v FROM panel\n").unwrap();
    put(&ctx, "offline", &d).unwrap();
    let html = export(&ctx, "offline").unwrap();
    let verify = r#"
const [bar,grid]=root.children;
const amount=()=>grid.children[0].children.find(e=>e.tag==='h2').textContent;
if(amount()!=='30')throw Error('initial KPI '+amount());
const param=bar.children[1].children[0];param.options[1].selected=true;param.value='1';param.handlers.change();
if(amount()!=='60')throw Error('param KPI '+amount());
param.value='0';param.handlers.change();
const slicer=bar.children[2].children[0];slicer.options[0].selected=true;slicer.handlers.change();
if(amount()!=='10')throw Error('slicer KPI '+amount());
slicer.options[1].selected=true;slicer.handlers.change();if(amount()!=='30')throw Error('multi-select KPI '+amount());
slicer.options.forEach(o=>o.selected=false);slicer.handlers.change();if(amount()!=='30')throw Error('clear KPI '+amount());
"#;
    run_offline_page(tmp.path(), &html, verify);
    let mut d = d.clone();
    d.filters[0].kind = "single".into();
    d.filters[0].default = json!("A");
    put(&ctx, "offline", &d).unwrap();
    let html = export(&ctx, "offline").unwrap();
    let verify="const grid=root.children[1];const amount=()=>grid.children[0].children.find(e=>e.tag==='h2').textContent;if(amount()!=='10')throw Error('single default KPI '+amount());";
    run_offline_page(tmp.path(), &html, verify);
}
#[test]
fn dashboard_theme_and_bad_maps_are_per_tile() {
    let tmp = tempfile::tempdir().unwrap();
    ops::init(tmp.path(), None).unwrap();
    let ctx = ops::Ctx::open(tmp.path(), &EngineConfig::default(), false).unwrap();
    let d=kalq_core::Dashboard::from_yaml("name: themed\ntheme: dark\npages:\n- id: main\n  tiles:\n  - id: good\n    kind: chart\n    sql: SELECT 'A' country,1 v\n    spec:\n      mark: bar\n      encoding: {x: {field: country}, y: {field: v}}\n  - id: bad\n    kind: map\n    sql: SELECT 'A' country,1 v\n    spec: {mark: choropleth}\n").unwrap();
    put(&ctx, "themed", &d).unwrap();
    let r = render(&ctx, "themed", &Default::default()).unwrap();
    assert_eq!(
        r["tiles"][0]["option"]["textStyle"]["color"], "#dce2ed",
        "{r}"
    );
    assert!(r["tiles"][1]["error"].is_string());
}
#[test]
fn storage_errors_legacy_names_and_read_only() {
    let tmp = tempfile::tempdir().unwrap();
    ops::init(tmp.path(), None).unwrap();
    let mut ctx = ops::Ctx::open(tmp.path(), &EngineConfig::default(), false).unwrap();
    assert_eq!(get(&ctx, "missing").unwrap_err().code, "not_found");
    assert_eq!(delete(&ctx, "missing").unwrap_err().code, "not_found");
    std::fs::create_dir_all(tmp.path().join("dashboards")).unwrap();
    std::fs::write(tmp.path().join("dashboards/legacy.yaml"), "- sales\n").unwrap();
    assert_eq!(list(&ctx).unwrap()[0].name, "legacy");
    let d = get(&ctx, "legacy").unwrap();
    ctx.read_only = true;
    assert_eq!(put(&ctx, "legacy", &d).unwrap_err().code, "read_only");
    assert_eq!(delete(&ctx, "legacy").unwrap_err().code, "read_only");
    assert!(get(&ctx, "../escape").is_err());
}
#[test]
fn sql_literal_sources_are_filtered() {
    let tmp = tempfile::tempdir().unwrap();
    ops::init(tmp.path(), None).unwrap();
    let ctx = ops::Ctx::open(tmp.path(), &EngineConfig::default(), false).unwrap();
    let d=kalq_core::Dashboard::from_yaml("name: literals\nfilters:\n- id: c\n  field: country\n  kind: list\npages:\n- id: main\n  tiles:\n  - id: t\n    kind: table\n    sql: SELECT * FROM (VALUES ('A',10),('B',20)) t(country,v)\n").unwrap();
    put(&ctx, "literals", &d).unwrap();
    let r = render(
        &ctx,
        "literals",
        &serde_json::from_value(json!({"filters":{"c":["A"]}})).unwrap(),
    )
    .unwrap();
    assert_eq!(r["tiles"][0]["table"]["rows"], json!([["A", 10]]), "{r}");
}
#[test]
fn saved_chart_resolves_registered_namespace() {
    let tmp = tempfile::tempdir().unwrap();
    ops::init(tmp.path(), None).unwrap();
    let mut ctx = ops::Ctx::open(tmp.path(), &EngineConfig::default(), false).unwrap();
    let csv = tmp.path().join("panel.csv");
    std::fs::write(&csv, "country,v\nA,10\nB,20\n").unwrap();
    ops::import(
        &mut ctx,
        &ops::ImportArgs {
            path: csv.to_string_lossy().into_owned(),
            name: Some("panel".into()),
            namespace: Some("data".into()),
            ..Default::default()
        },
    )
    .unwrap();
    std::fs::create_dir_all(tmp.path().join("charts")).unwrap();
    std::fs::write(tmp.path().join("charts/sales.yaml"),"mark: bar\nsource: {table: panel}\nencoding: {x: {field: country}, y: {field: v, aggregate: sum}}\n").unwrap();
    let d = kalq_core::Dashboard::from_yaml(
        "name: ns\npages:\n- id: main\n  tiles:\n  - {id: a, kind: chart, chart: sales}\n",
    )
    .unwrap();
    put(&ctx, "ns", &d).unwrap();
    let r = render(&ctx, "ns", &Default::default()).unwrap();
    assert!(r["tiles"][0]["error"].is_null(), "{r}");
    assert_eq!(
        r["tiles"][0]["option"]["series"][0]["data"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}
fn star_schema() -> (tempfile::TempDir, ops::Ctx) {
    let tmp = tempfile::tempdir().unwrap();
    ops::init(tmp.path(), None).unwrap();
    let mut ctx = ops::Ctx::open(tmp.path(), &EngineConfig::default(), false).unwrap();
    ctx.engine.exec("CREATE TABLE fact AS SELECT * FROM (VALUES ('AUS',10),('NZL',5),('USA',60)) t(iso3,v); CREATE TABLE dim AS SELECT * FROM (VALUES ('AUS','Oceania'),('NZL','Oceania'),('USA','Americas')) t(iso3,grp); CREATE TABLE lonely AS SELECT 1 x").unwrap();
    ops::model::relationship_add(
        &mut ctx,
        &json!({"from":{"table":"fact","column":"iso3"},"to":{"table":"dim","column":"iso3"},"cardinality":"many_to_one"}),
    )
    .unwrap();
    let d = kalq_core::Dashboard::from_yaml(
        r#"name: star
filters:
- {id: g, field: grp, kind: list}
pages:
- id: main
  tiles:
  - {id: bygrp, kind: table, sql: "SELECT grp, sum(v) v FROM fact JOIN dim USING (iso3) GROUP BY grp ORDER BY grp"}
  - {id: k, kind: kpi, sql: "SELECT sum(v) v FROM fact"}
  - {id: kn, kind: kpi, sql: "SELECT sum(v) v FROM fact", interactions: {"*": none}}
  - {id: kp, kind: kpi, sql: "SELECT sum(v) v FROM fact", interactions: {"*": none, bygrp: filter}}
  - {id: kh, kind: kpi, sql: "SELECT sum(v) v FROM fact", interactions: {"*": highlight}}
  - {id: th, kind: table, sql: "SELECT grp, sum(v) v FROM fact JOIN dim USING (iso3) GROUP BY grp ORDER BY grp", interactions: {"*": highlight}}
  - {id: lone, kind: kpi, sql: "SELECT sum(x) v FROM lonely"}
"#,
    )
    .unwrap();
    put(&ctx, "star", &d).unwrap();
    (tmp, ctx)
}
fn tile<'a>(r: &'a serde_json::Value, id: &str) -> &'a serde_json::Value {
    r["tiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == id)
        .unwrap()
}
fn render_json(ctx: &ops::Ctx, req: serde_json::Value) -> serde_json::Value {
    render(ctx, "star", &serde_json::from_value(req).unwrap()).unwrap()
}
#[test]
fn unqualified_cross_field_follows_relationships() {
    let (_tmp, ctx) = star_schema();
    let click = json!({"cross":[{"field":"grp","values":["Oceania"],"from":"bygrp"}]});
    let r = render_json(&ctx, click.clone());
    assert_eq!(tile(&r, "k")["kpi"]["value"], 15.0, "{r}");
    assert!(tile(&r, "k")["cross_note"].is_null(), "{r}");
    // Source tile is never filtered by its own click.
    assert_eq!(
        tile(&r, "bygrp")["table"]["rows"].as_array().unwrap().len(),
        2
    );
    // Qualified fields keep working.
    let r = render_json(
        &ctx,
        json!({"cross":[{"field":"dim.grp","values":["Oceania"],"from":"bygrp"}]}),
    );
    assert_eq!(tile(&r, "k")["kpi"]["value"], 15.0, "{r}");
    // Unrelated table: unfiltered and explained.
    let r = render_json(&ctx, click);
    assert_eq!(tile(&r, "lone")["kpi"]["value"], 1.0, "{r}");
    assert_eq!(
        tile(&r, "lone")["cross_note"],
        "Not filtered by grp: no relationship to dim",
        "{r}"
    );
}
#[test]
fn unqualified_filter_bar_field_follows_relationships() {
    let (_tmp, ctx) = star_schema();
    let r = render_json(&ctx, json!({"filters":{"g":["Oceania"]}}));
    assert_eq!(tile(&r, "k")["kpi"]["value"], 15.0, "{r}");
    assert_eq!(
        tile(&r, "bygrp")["table"]["rows"],
        json!([["Oceania", 15]]),
        "{r}"
    );
    // Filter-bar filters ignore interaction modes (they are not clicks).
    assert_eq!(tile(&r, "kn")["kpi"]["value"], 15.0, "{r}");
}
#[test]
fn ambiguous_cross_field_is_not_applied_and_noted() {
    let (_tmp, mut ctx) = star_schema();
    ctx.engine
        .exec("CREATE TABLE dim2 AS SELECT iso3, 'X' grp FROM dim")
        .unwrap();
    ops::model::relationship_add(
        &mut ctx,
        &json!({"from":{"table":"fact","column":"iso3"},"to":{"table":"dim2","column":"iso3"},"cardinality":"many_to_one"}),
    )
    .unwrap();
    // The clicked tile's own table disambiguates.
    let r = render_json(
        &ctx,
        json!({"cross":[{"field":"grp","values":["Oceania"],"from":"bygrp"}]}),
    );
    assert_eq!(tile(&r, "k")["kpi"]["value"], 15.0, "{r}");
    // Without a source tile, two related tables hold `grp`.
    let r = render_json(
        &ctx,
        json!({"cross":[{"field":"grp","values":["Oceania"]}]}),
    );
    assert_eq!(tile(&r, "k")["kpi"]["value"], 75.0, "{r}");
    let note = tile(&r, "k")["cross_note"].as_str().unwrap().to_owned();
    assert!(
        note.contains("ambiguous") && note.contains("dim2"),
        "{note}"
    );
}
#[test]
fn interactions_none_highlight_and_per_source_override() {
    let (_tmp, ctx) = star_schema();
    let r = render_json(
        &ctx,
        json!({"cross":[{"field":"grp","values":["Oceania"],"from":"bygrp"}]}),
    );
    assert_eq!(tile(&r, "kn")["kpi"]["value"], 75.0, "{r}");
    assert!(tile(&r, "kn")["cross_note"].is_null());
    assert_eq!(tile(&r, "kp")["kpi"]["value"], 15.0, "{r}");
    let th = tile(&r, "th");
    assert_eq!(th["table"]["rows"].as_array().unwrap().len(), 2, "{r}");
    assert_eq!(
        th["highlight"],
        json!([{"field":"grp","values":["Oceania"]}])
    );
    let kh = tile(&r, "kh");
    assert_eq!(kh["kpi"]["value"], 75.0, "{r}");
    assert!(kh["highlight"].is_null());
    assert_eq!(
        kh["cross_note"],
        "Not highlighted by grp: column not shown in this tile"
    );
    // Per-source key only overrides for that source.
    let r = render_json(
        &ctx,
        json!({"cross":[{"field":"grp","values":["Oceania"],"from":"th"}]}),
    );
    assert_eq!(tile(&r, "kp")["kpi"]["value"], 75.0, "{r}");
    assert_eq!(tile(&r, "k")["kpi"]["value"], 15.0, "{r}");
    // Dashboard-wide switch disables every interaction.
    let mut d = get(&ctx, "star").unwrap();
    d.cross_filter = false;
    put(&ctx, "star", &d).unwrap();
    let r = render_json(
        &ctx,
        json!({"cross":[{"field":"grp","values":["Oceania"],"from":"bygrp"}]}),
    );
    assert_eq!(tile(&r, "k")["kpi"]["value"], 75.0, "{r}");
    assert!(tile(&r, "th")["highlight"].is_null(), "{r}");
    // Unknown modes are rejected on save.
    d.pages[0].tiles[1]
        .extra
        .insert("interactions".into(), json!({"*": "dim"}));
    let e = put(&ctx, "star", &d).unwrap_err();
    assert!(
        e.message.contains("filter, highlight or none"),
        "{}",
        e.message
    );
}

// ---------------------------------------------------------------- parameters, rank, gallery
const PARAM_DASH: &str = r#"name: params
parameters:
- {id: year, label: Year, kind: select, values: {sql: "SELECT DISTINCT year FROM panel ORDER BY 1"}, default: last, play: true}
- {id: metric, label: Indicator, kind: select, options: [{label: Value, value: v, format: {suffix: "%"}}, {label: Double, value: "v*2"}]}
- {id: who, label: Countries, kind: multi, values: {sql: "SELECT DISTINCT country FROM panel ORDER BY 1"}, default: ["O'Brien"], max: 2}
- {id: iso, label: Code, kind: select, values: {sql: "SELECT country, upper(country) FROM panel ORDER BY 1"}, default: x}
pages:
- id: main
  tiles:
  - {id: k, kind: kpi, title: "Total {{metric.label}} {{year}}", sql: "SELECT year, sum({{metric}}) v FROM panel WHERE year <= {{year}} GROUP BY 1 ORDER BY 1", on_click: {set: metric, value: "v*2"}}
  - {id: r, kind: rank, title: "Top {{year}}", sql: "SELECT country AS label, {{metric}} AS value, upper(country) AS sub FROM panel WHERE year = {{year}} ORDER BY value DESC", limit: 1, on_click: {drill: detail, set: iso, from: label}}
  - {id: who, kind: table, sql: "SELECT country, sum(v) v FROM panel WHERE country IN {{who}} GROUP BY 1 ORDER BY 1"}
  - {id: line, kind: chart, chart: by_year}
  - {id: g, kind: gallery, groups: [{Second: [by_year]}, {First: [plain]}]}
  - {id: t, kind: text, markdown: "Selected {{who.label}} / {{iso.label}}"}
- id: detail
  hidden: true
  back: true
  tiles:
  - {id: n, kind: table, sql: "SELECT count(*) n FROM panel WHERE country = {{iso}}"}
"#;

fn param_project() -> (tempfile::TempDir, ops::Ctx) {
    let tmp = tempfile::tempdir().unwrap();
    ops::init(tmp.path(), None).unwrap();
    let mut ctx = ops::Ctx::open(tmp.path(), &EngineConfig::default(), false).unwrap();
    let csv = tmp.path().join("panel.csv");
    std::fs::write(
        &csv,
        "country,year,v\nO'Brien,2023,10\nO'Brien,2024,15\nx,2023,1\nx,2024,100\ny,2024,7\n",
    )
    .unwrap();
    ops::import(
        &mut ctx,
        &ops::ImportArgs {
            path: csv.to_string_lossy().into_owned(),
            name: Some("panel".into()),
            ..Default::default()
        },
    )
    .unwrap();
    std::fs::create_dir_all(tmp.path().join("charts")).unwrap();
    std::fs::write(tmp.path().join("charts/by_year.yaml"), "mark: line\ntitle: \"By year to {{year}}\"\nsource: {sql: \"SELECT year, country, v FROM panel WHERE country IN {{who}} AND year <= {{year}}\"}\nencoding: {x: {field: year}, y: {field: v}, color: {field: country}}\n").unwrap();
    std::fs::write(tmp.path().join("charts/plain.yaml"), "mark: bar\ntitle: Plain\nsource: {sql: \"SELECT country, v FROM panel\"}\nencoding: {x: {field: country}, y: {field: v, aggregate: sum}}\n").unwrap();
    put(
        &ctx,
        "params",
        &kalq_core::Dashboard::from_yaml(PARAM_DASH).unwrap(),
    )
    .unwrap();
    (tmp, ctx)
}

#[test]
fn parameters_substitute_validate_and_echo() {
    let (_tmp, ctx) = param_project();
    let p = params(&ctx, "params").unwrap();
    assert_eq!(p[0]["values"], json!([2023, 2024]));
    assert_eq!(p[0]["default"], 2024);
    assert_eq!(p[0]["play"], true);
    assert!(p[1]["values"].is_null() && p[1]["options"][1]["value"] == "v*2");
    assert_eq!(p[2]["default"], json!(["O'Brien"]));
    assert_eq!(p[2]["max"], 2);
    assert_eq!(p[3]["labels"], json!(["O'BRIEN", "X", "Y"]));
    let req = |v: serde_json::Value| -> RenderRequest { serde_json::from_value(v).unwrap() };
    let r = render(&ctx, "params", &Default::default()).unwrap();
    assert_eq!(r["params"]["year"], 2024);
    let k = tile(&r, "k");
    assert_eq!(k["title"], "Total Value 2024");
    assert_eq!(k["kpi"]["value"], 122.0, "{k}");
    assert_eq!(k["format"]["suffix"], "%", "option format is inherited");
    assert_eq!(k["on_click"], json!({"set":"metric","value":"v*2"}));
    let rank = tile(&r, "r");
    assert_eq!(
        rank["rank"],
        json!({"rows":[{"label":"x","value":100,"sub":"X"}],"total":3})
    );
    assert_eq!(rank["on_click"]["drill"], "detail");
    assert_eq!(tile(&r, "who")["table"]["rows"], json!([["O'Brien", 25]]));
    let line = tile(&r, "line");
    assert!(line["error"].is_null(), "{line}");
    assert_eq!(line["meta"]["title"], "By year to 2024");
    let g = &tile(&r, "g")["gallery"];
    assert_eq!(
        g,
        &json!([{"name":"by_year","title":"By year to 2024","group":"Second","mark":"line"},
                {"name":"plain","title":"Plain","group":"First","mark":"bar"}])
    );
    assert_eq!(tile(&r, "t")["markdown"], "Selected O'Brien / X");
    // provided values: canonicalised ("2023" -> 2023), raw options, quoted multi lists
    let r = render(
        &ctx,
        "params",
        &req(json!({"params":{"year":"2023","metric":"v*2","who":["x","O'Brien"]}})),
    )
    .unwrap();
    assert_eq!(tile(&r, "k")["kpi"]["value"], 22.0);
    assert!(tile(&r, "k")["format"].get("suffix").is_none());
    assert_eq!(
        tile(&r, "who")["table"]["rows"],
        json!([["O'Brien", 25], ["x", 101]])
    );
    let r = render(
        &ctx,
        "params",
        &req(json!({"page":"detail","params":{"iso":"y"}})),
    )
    .unwrap();
    assert_eq!(tile(&r, "n")["table"]["rows"], json!([[1]]));
    // anything outside the allowed values is a friendly 400, never substituted
    for (bad, why) in [
        (
            json!({"who":["x'); DROP TABLE panel; --"]}),
            "not one of its allowed values",
        ),
        (
            json!({"metric":"v); DROP TABLE panel; --"}),
            "not one of its allowed values",
        ),
        (
            json!({"year":"2024 OR 1=1"}),
            "not one of its allowed values",
        ),
        (json!({"who":["x","y","O'Brien"]}), "at most 2"),
        (json!({"year":[2023]}), "single value"),
        (json!({"sneaky":1}), "unknown parameter 'sneaky'"),
    ] {
        let e = render(&ctx, "params", &req(json!({ "params": bad }))).unwrap_err();
        assert!(e.message.contains(why), "{bad}: {}", e.message);
        assert!(!e.message.starts_with("invalid project"), "{}", e.message);
    }
    assert_eq!(
        ctx.engine.query("SELECT count(*) FROM panel").unwrap().rows[0][0],
        5
    );
    // defaults of SQL-valued parameters are checked against the data on save
    let bad = PARAM_DASH.replace("default: [\"O'Brien\"]", "default: [nobody]");
    let e = put(
        &ctx,
        "params",
        &kalq_core::Dashboard::from_yaml(&bad).unwrap(),
    )
    .unwrap_err();
    assert!(e.message.contains("nobody"), "{}", e.message);
}

#[test]
fn export_snapshots_follow_tile_dependencies() {
    let (_tmp, ctx) = param_project();
    let p = export_payload(&ctx, "params").unwrap();
    let tiles = &p["tiles"];
    // KPI depends on year (2 values) and metric (2 options): 4 states.
    assert_eq!(tiles["main:k"]["deps"], json!(["year", "metric"]));
    assert_eq!(tiles["main:k"]["states"].as_object().unwrap().len(), 4);
    assert_eq!(
        tiles["main:k"]["states"]["[2023,\"v*2\"]"]["kpi"]["value"],
        22.0
    );
    // A tile depending only on year has |year| states; the multi parameter is client-side.
    let line = &tiles["main:line"];
    assert_eq!(line["deps"], json!(["year"]));
    assert_eq!(line["states"].as_object().unwrap().len(), 2);
    assert_eq!(line["client_multi"], json!({"param":"who","by":"series"}));
    let s = &line["states"]["[2024]"];
    assert_eq!(s["client_multi"]["param"], "who");
    assert_eq!(
        s["option"]["series"].as_array().unwrap().len(),
        3,
        "all values rendered"
    );
    assert_eq!(tiles["main:who"]["deps"], json!([]));
    assert_eq!(
        tiles["main:who"]["client_multi"],
        json!({"param":"who","by":"rows","field":"country"})
    );
    assert_eq!(
        tiles["main:who"]["states"]["[]"]["table"]["rows"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(tiles["detail:n"]["deps"], json!(["iso"]));
    assert_eq!(tiles["detail:n"]["states"].as_object().unwrap().len(), 3);
    assert_eq!(tiles["main:t"]["deps"], json!(["iso"]));
    assert!(p["charts"]["by_year"].is_object() && p["charts"]["plain"].is_object());
    assert_eq!(p["params"][0]["id"], "year");
    let html = export(&ctx, "params").unwrap();
    assert!(html.contains("window.KalqOffline.mount(payload"));
    assert!(
        !html.contains(&kalq_viz::ECHARTS_GL_JS[..200]),
        "GL only when needed"
    );
    // the Studio renderer and CSS are injected when provided
    let assets = OfflineAssets {
        renderer_js: Some("window.KalqOffline={mount(){}};/*studio*/".into()),
        css: vec![".studio{}".into()],
    };
    let html = export_with(&ctx, "params", &assets).unwrap();
    assert!(html.contains("/*studio*/") && html.contains(".studio{}"));
    // caps name the tile
    let mut d = kalq_core::Dashboard::from_yaml(PARAM_DASH).unwrap();
    d.parameters[0].values = Some(json!({"sql":"SELECT i FROM range(900) t(i)"}));
    put(&ctx, "params", &d).unwrap();
    let e = export_payload(&ctx, "params").unwrap_err();
    assert!(
        e.message
            .contains("tile 'main:k' needs 1800 snapshots (year: 900 × metric: 2)")
            && e.message.contains("800"),
        "{}",
        e.message
    );
}

#[test]
fn cli_render_accepts_params() {
    let (tmp, _ctx) = param_project();
    drop(_ctx);
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_kalq"))
        .args(["--json", "--project"])
        .arg(tmp.path())
        .args([
            "dashboard",
            "render",
            "params",
            "--params",
            r#"{"year":2023,"metric":"v*2"}"#,
        ])
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["data"]["params"]["year"], 2023, "{v}");
    assert_eq!(tile(&v["data"], "k")["kpi"]["value"], 22.0);
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_kalq"))
        .args(["--json", "--project"])
        .arg(tmp.path())
        .args([
            "dashboard",
            "render",
            "params",
            "--params",
            r#"{"year":1999}"#,
        ])
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["ok"], false);
    assert!(v["error"]["message"].as_str().unwrap().contains("1999"));
}

fn check_saved_chart_pair(
    table: &str,
    rows: &str,
    control: serde_json::Value,
    ranked: serde_json::Value,
) -> serde_json::Value {
    let tmp = tempfile::tempdir().unwrap();
    ops::init(tmp.path(), None).unwrap();
    let mut ctx = ops::Ctx::open(tmp.path(), &EngineConfig::default(), false).unwrap();
    let csv = tmp.path().join("data.csv");
    std::fs::write(&csv, rows).unwrap();
    ops::import(
        &mut ctx,
        &ops::ImportArgs {
            path: csv.display().to_string(),
            name: Some(table.into()),
            ..Default::default()
        },
    )
    .unwrap();

    for (name, spec) in [("control", control), ("ranked", ranked)] {
        let preview = ops::chart_option(
            &mut ctx,
            &ops::ChartArgs {
                table: Some(table.into()),
                save: Some(name.into()),
                spec: Some(spec),
                ..Default::default()
            },
        )
        .unwrap();
        let saved = ops::chart_saved_option(&ctx, name).unwrap();
        assert_eq!(preview.option, saved.option, "saved chart {name}");
    }
    let dashboard = kalq_core::Dashboard::from_yaml(
        "name: orders\npages:\n- id: main\n  tiles:\n  - {id: control, kind: chart, chart: control}\n  - {id: ranked, kind: chart, chart: ranked}\n",
    )
    .unwrap();
    put(&ctx, "orders", &dashboard).unwrap();
    let live = render(&ctx, "orders", &Default::default()).unwrap();
    let offline = export_payload(&ctx, "orders").unwrap();
    for name in ["control", "ranked"] {
        let saved = ops::chart_saved_option(&ctx, name).unwrap().option;
        let tile = tile(&live, name);
        assert!(tile["error"].is_null(), "{tile}");
        assert_eq!(tile["option"], saved, "live tile {name}");
        assert_eq!(
            offline["tiles"][format!("main:{name}")]["states"]["[]"]["option"],
            saved,
            "offline tile {name}"
        );
    }
    live
}

#[test]
fn saved_chart_order_survives_dashboard_render_and_export() {
    // The highest-scoring region starts late. The two lowest tie in reverse name order.
    let ranked = json!({
        "mark": "bar",
        "encodings": {
            "x": {"field": "year"},
            "y": {"field": "sales", "aggregate": "sum"},
            "color": {"field": "region"}
        },
        "top_n": {"channel": "color", "n": 2, "other_label": "Other"}
    });
    let tied = json!({
        "mark": "bar",
        "encodings": {
            "x": {"field": "region"},
            "y": {"field": "sales", "aggregate": "sum", "sort": "desc"}
        }
    });
    let live = check_saved_chart_pair(
        "Regions",
        "region,year,sales\nZulu,2022,8\nZulu,2021,9\nBirch,2021,4\nBirch,2020,6\nDelta,2020,1\nAsh,2020,1\n",
        tied,
        ranked,
    );
    let tied = &tile(&live, "control")["option"];
    assert_eq!(
        tied["xAxis"]["data"],
        json!(["Zulu", "Birch", "Ash", "Delta"])
    );
    assert_eq!(tied["series"][0]["data"], json!([17, 10, 1, 1]));
    let ranked = &tile(&live, "ranked")["option"];
    assert_eq!(ranked["xAxis"]["data"], json!(["2020", "2021", "2022"]));
    assert_eq!(ranked["legend"]["data"], json!(["Zulu", "Birch", "Other"]));
    assert_eq!(ranked["series"][0]["data"], json!([null, 9, 8]));
    assert_eq!(ranked["series"][1]["data"], json!([6, 4, null]));
    assert_eq!(ranked["series"][2]["data"], json!([2, null, null]));
}

#[test]
fn ranked_colour_keeps_natural_product_order_across_dashboard_exports() {
    let control = json!({
        "mark": "bar",
        "encodings": {
            "x": {"field": "product"},
            "y": {"field": "sales", "aggregate": "sum"},
            "color": {"field": "region"}
        }
    });
    let mut ranked = control.clone();
    ranked["top_n"] = json!({"channel": "color", "n": 2, "other_label": "Other"});
    let live = check_saved_chart_pair(
        "Sales",
        "product,region,sales\nBeta,Zulu,9\nGamma,Zulu,8\nAlpha,Birch,6\nBeta,Birch,4\nAlpha,Other,2\n",
        control,
        ranked,
    );
    let plain = &tile(&live, "control")["option"];
    let ranked = &tile(&live, "ranked")["option"];
    assert_eq!(plain["xAxis"]["data"], json!(["Alpha", "Beta", "Gamma"]));
    assert_eq!(ranked["xAxis"]["data"], plain["xAxis"]["data"]);
    assert_eq!(plain["legend"]["data"], json!(["Birch", "Other", "Zulu"]));
    assert_eq!(ranked["legend"]["data"], json!(["Zulu", "Birch", "Other"]));
    for (i, (name, values)) in [
        ("Zulu", json!([null, 9, 8])),
        ("Birch", json!([6, 4, null])),
        ("Other", json!([2, null, null])),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(ranked["series"][i]["name"], name);
        assert_eq!(ranked["series"][i]["data"], values);
    }
}

/// Sums beyond 64 bits still show on a tile, and an offline page finds a long choice by its key.
#[test]
fn long_whole_numbers_on_tiles_and_offline_pages() {
    let tmp = tempfile::tempdir().unwrap();
    ops::init(tmp.path(), Some("test")).unwrap();
    let ctx = ops::Ctx::open(tmp.path(), &EngineConfig::default(), false).unwrap();
    let d=kalq_core::Dashboard::from_yaml("name: long\nparameters:\n- {id: k, kind: select, values: [1, 9007199254740993], default: 1}\npages:\n- id: main\n  tiles:\n  - id: big\n    kind: kpi\n    sql: SELECT * FROM (VALUES (18446744073709551616::HUGEINT), (36893488147419103232::HUGEINT)) t(v)\n  - id: ids\n    kind: table\n    sql: SELECT {{k}} AS id\n").unwrap();
    put(&ctx, "long", &d).unwrap();
    let r = render(&ctx, "long", &RenderRequest::default()).unwrap();
    assert_eq!(
        r["tiles"][0]["kpi"]["value"],
        json!(36893488147419103232_f64),
        "{r}"
    );
    assert_eq!(
        r["tiles"][0]["kpi"]["delta"],
        json!(18446744073709551616_f64)
    );
    let html = export(&ctx, "long").unwrap();
    assert!(html.contains(r#""[\"9007199254740993\"]""#));
    assert!(html.contains(r#"[["9007199254740993"]]"#));
}

/// The same long number as text and as a number would share one result on an offline page.
#[test]
fn offline_choices_that_look_alike_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    ops::init(tmp.path(), Some("test")).unwrap();
    let ctx = ops::Ctx::open(tmp.path(), &EngineConfig::default(), false).unwrap();
    let d=kalq_core::Dashboard::from_yaml("name: twin\nparameters:\n- {id: k, kind: select, values: [\"9007199254740992\", 9007199254740992], default: \"9007199254740992\"}\npages:\n- id: main\n  tiles:\n  - id: t\n    kind: table\n    sql: SELECT typeof({{k}}) AS t\n").unwrap();
    put(&ctx, "twin", &d).unwrap();
    let er = export(&ctx, "twin").unwrap_err();
    assert!(er.message.contains("same long number"), "{}", er.message);
}
