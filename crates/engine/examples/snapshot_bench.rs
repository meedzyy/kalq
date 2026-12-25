//! Columnar-snapshot benchmark (see bench/README notes in the engine report).
//!
//! ```sh
//! cargo run --release -p kalq-engine --example snapshot_bench -- gen  bench/data/snap 20000000
//! /usr/bin/time -l cargo run --release -p kalq-engine --example snapshot_bench -- run bench/data/snap snap
//! /usr/bin/time -l cargo run --release -p kalq-engine --example snapshot_bench -- run bench/data/snap direct
//! ```
//! `gen` writes `events.csv` whose `sex` (F/M) and `code` (int) columns break the sniffer
//! after row 5M. `direct` is the pre-snapshot view over the text (`snapshot: false`, with
//! the `types` workaround so it can be queried at all); `snap` reads the Parquet snapshot.

use kalq_core::{Format, Project, Source, TableDef};
use kalq_engine::Engine;
use std::time::Instant;

fn main() -> kalq_engine::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::path::PathBuf::from(args.get(1).expect("usage: gen|run DIR ..."));
    match args[0].as_str() {
        "gen" => {
            let n: u64 = args.get(2).map_or(20_000_000, |s| s.parse().unwrap());
            std::fs::create_dir_all(&dir)?;
            let e = Engine::open_memory()?;
            let t = Instant::now();
            e.exec(&format!(
                "COPY (SELECT range AS id, 'g' || lpad((hash(range) % 100)::VARCHAR, 3, '0') AS grp, \
                 round((hash(range * 7) % 100000) / 100.0, 2) AS v, \
                 DATE '2015-01-01' + (range % 4000)::INTEGER AS d, \
                 CASE WHEN range < 5000000 OR range % 2 = 0 THEN 'F' ELSE 'M' END AS sex, \
                 CASE WHEN range > 5000000 AND range % 1000 = 0 THEN 'X' || range ELSE (range % 997)::VARCHAR END AS code, \
                 'lorem-ipsum-dolor-sit-amet-' || range AS note FROM range({n})) \
                 TO '{}' (HEADER, DELIMITER ',')",
                dir.join("events.csv").display()
            ))?;
            println!("gen {n} rows: {:.2}s", t.elapsed().as_secs_f64());
        }
        "run" => {
            let mode = args.get(2).map_or("snap", String::as_str);
            let mut def = TableDef {
                name: "events".into(),
                source: Source {
                    path: Some("events.csv".into()),
                    ..Default::default()
                },
                format: Format::Csv,
                options: Default::default(),
                schema: None,
            };
            if mode == "direct" {
                def.options.insert("snapshot".into(), false.into());
                def.options.insert(
                    "types".into(),
                    serde_json::json!({"sex": "VARCHAR", "code": "VARCHAR"}),
                );
            }
            let mut p = Project::new("bench", &dir);
            p.tables = vec![def];
            let t = Instant::now();
            let e = Engine::open(&p)?;
            println!("{mode} open: {:.2}s", t.elapsed().as_secs_f64());
            for w in e.take_warnings() {
                println!("  warning: {w}");
            }
            for (label, sql) in [
                (
                    "group-by",
                    "SELECT grp, COUNT(*), SUM(v), AVG(v) FROM events GROUP BY grp",
                ),
                (
                    "filtered count",
                    "SELECT COUNT(*) FROM events WHERE sex = 'M' AND d >= DATE '2020-01-01'",
                ),
            ] {
                let t = Instant::now();
                let r = e.query(sql)?;
                println!(
                    "{mode} {label}: {:.2}s ({} rows)",
                    t.elapsed().as_secs_f64(),
                    r.row_count()
                );
            }
        }
        // Alternative strategy, for comparison: all-VARCHAR staging Parquet, one aggregate
        // type check over it, then a typed rewrite from staging.
        "stage" => {
            let csv = dir.join("events.csv");
            let stage = dir.join("stage.parquet");
            let out = dir.join("staged_final.parquet");
            let e = Engine::open_memory()?;
            let t = Instant::now();
            e.exec(&format!(
                "COPY (SELECT * FROM read_csv_auto('{}', all_varchar=true)) TO '{}' (FORMAT parquet, COMPRESSION zstd)",
                csv.display(),
                stage.display()
            ))?;
            let t1 = t.elapsed().as_secs_f64();
            let from = format!("read_parquet('{}')", stage.display());
            let r = e.query(&format!(
                "SELECT COUNT(*) FILTER (WHERE TRY_CAST(id AS BIGINT) IS NULL), \
                 COUNT(*) FILTER (WHERE TRY_CAST(v AS DOUBLE) IS NULL), \
                 COUNT(*) FILTER (WHERE TRY_CAST(d AS DATE) IS NULL), \
                 COUNT(*) FILTER (WHERE TRY_CAST(code AS BIGINT) IS NULL), \
                 COUNT(*) FILTER (WHERE lower(sex) NOT IN ('true','false','t','f','1','0')) FROM {from}"
            ))?;
            let t2 = t.elapsed().as_secs_f64();
            e.exec(&format!(
                "COPY (SELECT id::BIGINT AS id, grp, v::DOUBLE AS v, d::DATE AS d, sex, code, note FROM {from}) \
                 TO '{}' (FORMAT parquet, COMPRESSION zstd)",
                out.display()
            ))?;
            println!(
                "stage: varchar parse {t1:.2}s, check {:.2}s, typed rewrite {:.2}s, total {:.2}s ({:?})",
                t2 - t1,
                t.elapsed().as_secs_f64() - t2,
                t.elapsed().as_secs_f64(),
                r.rows[0]
            );
            std::fs::remove_file(stage)?;
            std::fs::remove_file(out)?;
        }
        o => panic!("unknown command {o}"),
    }
    Ok(())
}
