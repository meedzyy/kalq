//! Query result exports.

use crate::Result;
use duckdb_arrow::*;
use kalq_core::Error;
use kalq_engine::{quote_lit, Engine, RecordBatch, SchemaRef};
use rust_xlsxwriter::{Color, Format, Workbook};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Csv,
    Tsv,
    Parquet,
    Json,
    Ndjson,
    Xlsx,
    Arrow,
}

impl ExportFormat {
    pub fn from_extension(ext: &str) -> Option<ExportFormat> {
        Some(match ext.to_ascii_lowercase().as_str() {
            "csv" => Self::Csv,
            "tsv" => Self::Tsv,
            "parquet" => Self::Parquet,
            "json" => Self::Json,
            "ndjson" | "jsonl" => Self::Ndjson,
            "xlsx" => Self::Xlsx,
            "arrow" | "ipc" | "feather" => Self::Arrow,
            _ => return None,
        })
    }
}

/// Export the result of `sql` to `out`. Returns the number of rows written.
pub fn export(engine: &Engine, sql: &str, format: ExportFormat, out: &Path) -> Result<u64> {
    if let Some(p) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(p)?;
    }
    let sql = sql.trim().trim_end_matches(';').trim();
    // Every export runs through `COPY (sql) TO` or a stream of `sql`: only ever one read
    // statement, as DuckDB parses it (the engine's execution-time guard).
    engine.check_single_read(sql)?;
    match format {
        ExportFormat::Xlsx => export_xlsx(engine, sql, out),
        ExportFormat::Arrow => export_arrow(engine, sql, out),
        f => {
            let opts = match f {
                ExportFormat::Csv => "FORMAT csv, HEADER true",
                ExportFormat::Tsv => "FORMAT csv, HEADER true, DELIMITER '\\t'",
                ExportFormat::Parquet => "FORMAT parquet, COMPRESSION zstd",
                ExportFormat::Json => "FORMAT json, ARRAY true",
                ExportFormat::Ndjson => "FORMAT json, ARRAY false",
                _ => unreachable!(),
            };
            copy_to(engine, sql, out, opts)
        }
    }
}

pub(crate) fn copy_to(engine: &Engine, sql: &str, out: &Path, opts: &str) -> Result<u64> {
    let sql = if opts.contains("FORMAT parquet") {
        engine.exact_for_parquet(sql)
    } else {
        sql.to_owned()
    };
    let r = engine.query(&format!(
        "COPY ({sql}) TO {} ({opts})",
        quote_lit(&out.to_string_lossy())
    ))?;
    Ok(r.rows
        .first()
        .and_then(|r| r.first())
        .and_then(|v| v.as_u64())
        .unwrap_or(0))
}

fn export_arrow(engine: &Engine, sql: &str, out: &Path) -> Result<u64> {
    use arrow_ipc::writer::FileWriter;
    let file = std::fs::File::create(out)?;
    let mut writer: Option<FileWriter<std::fs::File>> = None;
    let mut file = Some(file);
    let mut rows = 0u64;
    let schema = engine.stream_arrow(sql, |schema, b| {
        if writer.is_none() {
            writer = Some(
                FileWriter::try_new(file.take().unwrap(), schema)
                    .map_err(|e| Error::Engine(e.to_string()))?,
            );
        }
        rows += b.num_rows() as u64;
        writer
            .as_mut()
            .unwrap()
            .write(b)
            .map_err(|e| Error::Engine(e.to_string()))
    })?;
    // empty result: still write a valid file with the schema
    let mut w = match writer {
        Some(w) => w,
        None => FileWriter::try_new(file.take().unwrap(), &schema)
            .map_err(|e| Error::Engine(e.to_string()))?,
    };
    w.finish().map_err(|e| Error::Engine(e.to_string()))?;
    Ok(rows)
}

const EXCEL_MAX_ROWS: u64 = 1_048_576;
const EXCEL_EPOCH_OFFSET_DAYS: f64 = 25569.0; // 1970-01-01 as Excel serial

fn xerr(e: rust_xlsxwriter::XlsxError) -> Error {
    Error::Engine(format!("xlsx: {e}"))
}

fn export_xlsx(engine: &Engine, sql: &str, out: &Path) -> Result<u64> {
    let mut wb = Workbook::new();
    // Since rust_xlsxwriter 0.100 this returns a Result: it can fail when no temporary file can be made.
    let ws = wb.add_worksheet_with_constant_memory().map_err(xerr)?;
    ws.set_name("Sheet1").map_err(xerr)?;
    let head = Format::new()
        .set_bold()
        .set_background_color(Color::RGB(0xD9E1F2))
        .set_border_bottom(rust_xlsxwriter::FormatBorder::Thin);
    let date_fmt = Format::new().set_num_format("yyyy-mm-dd");
    let ts_fmt = Format::new().set_num_format("yyyy-mm-dd hh:mm:ss");

    let mut row: u32 = 0;
    let mut header_done = false;
    let mut total = 0u64;
    let mut ncols = 0u16;
    let schema = engine.stream_arrow(sql, |schema, b| {
        if !header_done {
            write_header(ws, schema, &head)?;
            header_done = true;
            ncols = schema.fields().len() as u16;
            row = 1;
        }
        total += b.num_rows() as u64;
        if total > EXCEL_MAX_ROWS - 1 {
            return Err(Error::Unsupported(format!(
                "result has more than {} rows; XLSX limit exceeded (use parquet/csv)",
                EXCEL_MAX_ROWS - 1
            )));
        }
        write_batch(ws, b, row, &date_fmt, &ts_fmt)?;
        row += b.num_rows() as u32;
        Ok(())
    })?;
    if !header_done {
        write_header(ws, &schema, &head)?;
        ncols = schema.fields().len() as u16;
    }
    ws.set_freeze_panes(1, 0).map_err(xerr)?;
    if ncols > 0 {
        ws.autofilter(0, 0, row.max(1), ncols - 1).map_err(xerr)?;
    }
    wb.save(out).map_err(xerr)?;
    Ok(total)
}

fn write_header(
    ws: &mut rust_xlsxwriter::Worksheet,
    schema: &SchemaRef,
    head: &Format,
) -> Result<()> {
    for (c, f) in schema.fields().iter().enumerate() {
        ws.write_string_with_format(0, c as u16, f.name(), head)
            .map_err(xerr)?;
        ws.set_column_width(c as u16, (f.name().chars().count() as f64 + 4.0).max(10.0))
            .map_err(xerr)?;
    }
    Ok(())
}

enum ColW {
    Num(Float64Array),
    Bool(BooleanArray),
    Str(StringArray),
    Date(Date32Array),
    Ts(Int64Array, f64),
    /// pre-formatted cells; bool = try numeric
    Fmt(Vec<Option<String>>, bool),
}

fn prepare(col: &ArrayRef) -> Result<ColW> {
    use kalq_engine::arrow::compute::cast;
    use DataType::*;
    let ce = |e: kalq_engine::arrow::error::ArrowError| Error::Engine(e.to_string());
    Ok(match col.data_type() {
        Int64 | UInt64 => {
            let opts = FormatOptions::default();
            let f = ArrayFormatter::try_new(col.as_ref(), &opts).map_err(ce)?;
            let v = (0..col.len())
                .map(|i| (!col.is_null(i)).then(|| f.value(i).to_string()))
                .collect();
            ColW::Fmt(v, true)
        }
        Int8 | Int16 | Int32 | UInt8 | UInt16 | UInt32 | Float32 | Float64 => {
            let a = cast(col, &Float64).map_err(ce)?;
            ColW::Num(a.as_any().downcast_ref::<Float64Array>().unwrap().clone())
        }
        Boolean => ColW::Bool(col.as_any().downcast_ref::<BooleanArray>().unwrap().clone()),
        Utf8 => ColW::Str(col.as_any().downcast_ref::<StringArray>().unwrap().clone()),
        Date32 => ColW::Date(col.as_any().downcast_ref::<Date32Array>().unwrap().clone()),
        Timestamp(unit, None) => {
            let per_day = match unit {
                TimeUnit::Second => 86_400.0,
                TimeUnit::Millisecond => 86_400e3,
                TimeUnit::Microsecond => 86_400e6,
                TimeUnit::Nanosecond => 86_400e9,
            };
            ColW::Ts(cast_to_i64(col), per_day)
        }
        t => {
            let opts = FormatOptions::default();
            let f = ArrayFormatter::try_new(col.as_ref(), &opts).map_err(ce)?;
            let v = (0..col.len())
                .map(|i| (!col.is_null(i)).then(|| f.value(i).to_string()))
                .collect();
            ColW::Fmt(v, matches!(t, Decimal128(..) | Decimal256(..)))
        }
    })
}

/// Rows are written in row-major order (required by constant-memory mode).
fn write_batch(
    ws: &mut rust_xlsxwriter::Worksheet,
    b: &RecordBatch,
    row0: u32,
    date_fmt: &Format,
    ts_fmt: &Format,
) -> Result<()> {
    let cols = b
        .columns()
        .iter()
        .map(prepare)
        .collect::<Result<Vec<_>>>()?;
    for i in 0..b.num_rows() {
        let r = row0 + i as u32;
        for (ci, col) in cols.iter().enumerate() {
            let c = ci as u16;
            match col {
                ColW::Num(a) => {
                    if !a.is_null(i) && a.value(i).is_finite() {
                        ws.write_number(r, c, a.value(i)).map_err(xerr)?;
                    }
                }
                ColW::Bool(a) => {
                    if !a.is_null(i) {
                        ws.write_boolean(r, c, a.value(i)).map_err(xerr)?;
                    }
                }
                ColW::Str(a) => {
                    if !a.is_null(i) {
                        ws.write_string(r, c, a.value(i)).map_err(xerr)?;
                    }
                }
                ColW::Date(a) => {
                    if !a.is_null(i) {
                        ws.write_number_with_format(
                            r,
                            c,
                            a.value(i) as f64 + EXCEL_EPOCH_OFFSET_DAYS,
                            date_fmt,
                        )
                        .map_err(xerr)?;
                    }
                }
                ColW::Ts(a, per_day) => {
                    if !a.is_null(i) {
                        ws.write_number_with_format(
                            r,
                            c,
                            a.value(i) as f64 / per_day + EXCEL_EPOCH_OFFSET_DAYS,
                            ts_fmt,
                        )
                        .map_err(xerr)?;
                    }
                }
                ColW::Fmt(v, numeric) => {
                    if let Some(s) = &v[i] {
                        // Excel rounds a longer whole number (2^53): it is written as text.
                        let rounds = s
                            .parse::<i128>()
                            .is_ok_and(|x| x.unsigned_abs() > 9_007_199_254_740_992);
                        match (*numeric && !rounds, s.parse::<f64>()) {
                            (true, Ok(x)) => ws.write_number(r, c, x).map_err(xerr)?,
                            _ => ws.write_string(r, c, s).map_err(xerr)?,
                        };
                    }
                }
            }
        }
    }
    Ok(())
}

fn cast_to_i64(col: &ArrayRef) -> Int64Array {
    use kalq_engine::arrow::compute::cast;
    let a = cast(col, &DataType::Int64).expect("timestamp -> int64");
    a.as_any().downcast_ref::<Int64Array>().unwrap().clone()
}

/// Local re-exports of the arrow items we need (arrow comes via duckdb).
mod duckdb_arrow {
    pub use kalq_engine::arrow::array::{
        Array, ArrayRef, BooleanArray, Date32Array, Float64Array, Int64Array, StringArray,
    };
    pub use kalq_engine::arrow::datatypes::{DataType, TimeUnit};
    pub use kalq_engine::arrow::util::display::{ArrayFormatter, FormatOptions};
}
