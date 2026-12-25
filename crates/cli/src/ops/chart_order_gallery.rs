//! Export the checked-in 67-chart gallery from the regular synthetic Atlas fixtures.

use std::{fs, path::Path};

use kalq_engine::EngineConfig;

use super::render_saved_meta;
use crate::ops::{self, Ctx};

const FIXTURES: &str =
    include_str!("../../../../example-projects/_shared/fixtures/world-economy.json");

fn materialize(project: &Path, descending: bool) -> Ctx {
    let example = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../example-projects/world-economy/kalq-project");
    fs::create_dir_all(project).unwrap();
    fs::copy(example.join("project.yaml"), project.join("project.yaml")).unwrap();
    for folder in ["charts", "dashboards"] {
        fs::create_dir_all(project.join(folder)).unwrap();
        for entry in fs::read_dir(example.join(folder)).unwrap() {
            let entry = entry.unwrap();
            if entry.path().extension().is_some_and(|ext| ext == "yaml") {
                fs::copy(entry.path(), project.join(folder).join(entry.file_name())).unwrap();
            }
        }
    }

    let scratch = tempfile::tempdir().unwrap();
    ops::init(scratch.path(), Some("Synthetic fixture writer")).unwrap();
    let config = EngineConfig::default();
    let writer = Ctx::open(scratch.path(), &config, false).unwrap();
    let fixtures: serde_json::Value = serde_json::from_str(FIXTURES).unwrap();
    let direction = if descending { "DESC" } else { "ASC" };
    for (path, sql) in fixtures["files"].as_object().unwrap() {
        let relative = Path::new(path);
        assert_eq!(relative.parent(), Some(Path::new("data/raw")));
        let sql = if let Some(text) = sql.as_str() {
            text.to_owned()
        } else {
            sql.as_array()
                .unwrap()
                .iter()
                .map(|line| line.as_str().unwrap())
                .collect::<Vec<_>>()
                .join("\n")
        };
        // Use the same staged export as the example runner's query --out. The
        // writer's DuckDB catalog cannot write into a separate project.
        ops::export(
            &writer,
            &ops::ExportArgs {
                sql: Some(format!(
                    "SELECT * FROM ({sql}) AS fixture ORDER BY ALL {direction}"
                )),
                out: project.join(relative),
                ..Default::default()
            },
        )
        .unwrap_or_else(|error| panic!("{path}: {error}"));
    }
    Ctx::open(project, &config, false).unwrap()
}

fn option_bytes(html: &str) -> &str {
    html.lines()
        .find_map(|line| line.trim().strip_prefix("var option = "))
        .expect("offline chart options")
}

#[test]
fn world_economy_gallery_exports_identical_options_with_permuted_ties() {
    let tmp = tempfile::tempdir().unwrap();
    let a = materialize(&tmp.path().join("first"), false);
    let b = materialize(&tmp.path().join("second"), true);
    let names = ops::chart_list(&a);
    assert_eq!(names.len(), 67);

    let mut changed_inputs = 0;
    let mut different = Vec::new();
    for name in names {
        let (spec, first, _) =
            render_saved_meta(&a, &name).unwrap_or_else(|error| panic!("{name}: {error}"));
        let (_, mut second, _) =
            render_saved_meta(&b, &name).unwrap_or_else(|error| panic!("{name}: {error}"));

        // Force actual result ties to move, independently of physical Parquet row order.
        // For the saved ranking, gdp_tn is the author key. For generated order, the
        // plan supplies the keys. Without keys all rows tie, so the entire table reverses.
        let key_index = |field: &str| {
            second
                .data
                .col_index(field)
                .unwrap_or_else(|| panic!("{name}: missing ordering field {field}"))
        };
        let keys: Vec<_> = if name == "gdp_ranking" {
            vec![key_index("gdp_tn")]
        } else {
            second
                .intent
                .iter()
                .map(|term| key_index(&term.field))
                .collect()
        };
        let mut start = 0;
        while start < second.data.len() {
            let mut end = start + 1;
            while end < second.data.len()
                && keys
                    .iter()
                    .all(|&i| second.data.rows[start][i] == second.data.rows[end][i])
            {
                end += 1;
            }
            second.data.rows[start..end].reverse();
            start = end;
        }
        changed_inputs += usize::from(first.data.rows != second.data.rows);
        let first_html = kalq_viz::html::render_html_with_order(&spec, &first.data, &first.intent);
        let second_html =
            kalq_viz::html::render_html_with_order(&spec, &second.data, &second.intent);
        if option_bytes(&first_html) != option_bytes(&second_html) {
            different.push(name);
        }
    }
    assert!(changed_inputs > 0, "permutation must change result rows");
    assert!(different.is_empty(), "changed options: {different:?}");
    println!("67 identical options, {changed_inputs} chart inputs changed order");
    report_table_and_kpi_differences(&a, &b);
}

// Diagnostic only. Reuse both materializations from the gallery test.
fn report_table_and_kpi_differences(a: &Ctx, b: &Ctx) {
    let mut compared = 0;
    let mut different = Vec::new();
    for dashboard in ops::dashboards::list(a).unwrap() {
        for page in dashboard.pages {
            let targets: Vec<_> = page
                .tiles
                .iter()
                .filter(|tile| matches!(tile.kind.as_str(), "table" | "kpi"))
                .collect();
            if targets.is_empty() {
                continue;
            }
            let request = ops::dashboards::RenderRequest {
                page: Some(page.id.clone()),
                ..Default::default()
            };
            let first = ops::dashboards::render(a, &dashboard.name, &request).unwrap();
            let second = ops::dashboards::render(b, &dashboard.name, &request).unwrap();
            for tile in targets {
                let find = |value: &serde_json::Value| {
                    value["tiles"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|entry| entry["id"].as_str() == Some(tile.id.as_str()))
                        .unwrap_or_else(|| panic!("missing tile {}", tile.id))[tile.kind.as_str()]
                    .clone()
                };
                let x = find(&first);
                let y = find(&second);
                assert!(!x.is_null() && !y.is_null(), "tile {} failed", tile.id);
                compared += 1;
                if x != y {
                    different.push(format!(
                        "{}:{}:{} ({})",
                        dashboard.name, page.id, tile.id, tile.kind
                    ));
                }
            }
        }
    }
    assert!(compared > 0);
    println!("{compared} table and KPI tiles compared, differences: {different:?}");
}
