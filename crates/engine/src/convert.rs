//! Arrow -> JSON row conversion and type naming.

use duckdb::arrow::array::{
    Array, ArrayRef, AsArray, BooleanArray, Float32Array, Float64Array, Int16Array, Int32Array,
    Int64Array, Int8Array, LargeStringArray, StringArray, UInt16Array, UInt32Array, UInt64Array,
    UInt8Array,
};
use duckdb::arrow::datatypes::{DataType, TimeUnit};
use duckdb::arrow::record_batch::RecordBatch;
use duckdb::arrow::util::display::{ArrayFormatter, FormatOptions};
use serde_json::Value;

/// DuckDB-flavoured type name for an Arrow type.
pub fn arrow_type_name(t: &DataType) -> String {
    match t {
        DataType::Boolean => "BOOLEAN".into(),
        DataType::Int8 => "TINYINT".into(),
        DataType::Int16 => "SMALLINT".into(),
        DataType::Int32 => "INTEGER".into(),
        DataType::Int64 => "BIGINT".into(),
        DataType::UInt8 => "UTINYINT".into(),
        DataType::UInt16 => "USMALLINT".into(),
        DataType::UInt32 => "UINTEGER".into(),
        DataType::UInt64 => "UBIGINT".into(),
        DataType::Float32 => "FLOAT".into(),
        DataType::Float64 => "DOUBLE".into(),
        DataType::Utf8 | DataType::LargeUtf8 | DataType::Utf8View => "VARCHAR".into(),
        DataType::Binary | DataType::LargeBinary => "BLOB".into(),
        DataType::Date32 | DataType::Date64 => "DATE".into(),
        DataType::Time32(_) | DataType::Time64(_) => "TIME".into(),
        DataType::Timestamp(_, Some(_)) => "TIMESTAMPTZ".into(),
        DataType::Timestamp(TimeUnit::Second, None) => "TIMESTAMP_S".into(),
        DataType::Timestamp(TimeUnit::Millisecond, None) => "TIMESTAMP_MS".into(),
        DataType::Timestamp(TimeUnit::Microsecond, None) => "TIMESTAMP".into(),
        DataType::Timestamp(TimeUnit::Nanosecond, None) => "TIMESTAMP_NS".into(),
        DataType::Decimal128(p, s) | DataType::Decimal256(p, s) => format!("DECIMAL({p},{s})"),
        DataType::Interval(_) => "INTERVAL".into(),
        DataType::List(f) | DataType::LargeList(f) => {
            format!("{}[]", arrow_type_name(f.data_type()))
        }
        other => other.to_string().to_uppercase(),
    }
}

fn num_f64(x: f64) -> Value {
    serde_json::Number::from_f64(x).map_or(Value::Null, Value::Number)
}

macro_rules! prim {
    ($col:expr, $ty:ty, $rows:expr, $off:expr, $conv:expr) => {{
        let a = $col.as_any().downcast_ref::<$ty>().unwrap();
        for i in 0..a.len() {
            if !a.is_null(i) {
                $rows[$off + i].push($conv(a.value(i)));
            } else {
                $rows[$off + i].push(Value::Null);
            }
        }
    }};
}

fn append_column(col: &ArrayRef, rows: &mut [Vec<Value>], off: usize) {
    use DataType::*;
    match col.data_type() {
        Boolean => prim!(col, BooleanArray, rows, off, Value::Bool),
        Int8 => prim!(col, Int8Array, rows, off, Value::from),
        Int16 => prim!(col, Int16Array, rows, off, Value::from),
        Int32 => prim!(col, Int32Array, rows, off, Value::from),
        Int64 => prim!(col, Int64Array, rows, off, Value::from),
        UInt8 => prim!(col, UInt8Array, rows, off, Value::from),
        UInt16 => prim!(col, UInt16Array, rows, off, Value::from),
        UInt32 => prim!(col, UInt32Array, rows, off, Value::from),
        UInt64 => prim!(col, UInt64Array, rows, off, Value::from),
        Float32 => prim!(col, Float32Array, rows, off, |v: f32| num_f64(v as f64)),
        Float64 => prim!(col, Float64Array, rows, off, num_f64),
        Utf8 => prim!(col, StringArray, rows, off, |v: &str| Value::String(
            v.to_owned()
        )),
        LargeUtf8 => prim!(col, LargeStringArray, rows, off, |v: &str| Value::String(
            v.to_owned()
        )),
        Utf8View => {
            let a = col.as_string_view();
            for i in 0..a.len() {
                rows[off + i].push(if a.is_null(i) {
                    Value::Null
                } else {
                    Value::String(a.value(i).to_owned())
                });
            }
        }
        Decimal128(..) | Decimal256(..) => fmt_column(col, rows, off, true),
        _ => fmt_column(col, rows, off, false),
    }
}

fn fmt_column(col: &ArrayRef, rows: &mut [Vec<Value>], off: usize, numeric: bool) {
    let opts = FormatOptions::default().with_null("");
    match ArrayFormatter::try_new(col.as_ref(), &opts) {
        Ok(f) => {
            for i in 0..col.len() {
                if col.is_null(i) {
                    rows[off + i].push(Value::Null);
                    continue;
                }
                let s = f.value(i).to_string();
                let v = if numeric {
                    s.parse::<i64>()
                        .map(Value::from)
                        .or_else(|_| s.parse::<u64>().map(Value::from))
                        .or_else(|er| {
                            // A whole number beyond 64 bits keeps its digits, as text.
                            if s.trim_start_matches('-')
                                .bytes()
                                .all(|b| b.is_ascii_digit())
                            {
                                return Err(er.to_string());
                            }
                            s.parse::<f64>().map(num_f64).map_err(|e| e.to_string())
                        })
                        .unwrap_or(Value::String(s))
                } else {
                    Value::String(s)
                };
                rows[off + i].push(v);
            }
        }
        Err(_) => {
            for i in 0..col.len() {
                rows[off + i].push(Value::Null);
            }
        }
    }
}

/// Convert record batches into JSON rows (column-at-a-time to avoid per-cell dispatch).
pub fn batches_to_rows(batches: &[RecordBatch]) -> Vec<Vec<Value>> {
    let total: usize = batches.iter().map(|b| b.num_rows()).sum();
    let ncols = batches.first().map_or(0, |b| b.num_columns());
    let mut rows: Vec<Vec<Value>> = (0..total).map(|_| Vec::with_capacity(ncols)).collect();
    let mut off = 0;
    for b in batches {
        for col in b.columns() {
            append_column(col, &mut rows, off);
        }
        off += b.num_rows();
    }
    rows
}
