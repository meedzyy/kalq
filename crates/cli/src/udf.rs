//! Plugin functions as DuckDB vectorised scalar functions.
//!
//! `VArrowScalar::signatures()` is static, so the argument shape (arity, which arguments are
//! integers, integer result) is carried in const generics; the plugin/function binding lives in
//! the per-registration state. Plugin ABI v1 is numeric only (f64 / i64): arguments are cast to
//! the declared type by DuckDB, NULL inputs are replaced by 0 for the batch call and the
//! corresponding output rows are NULL.

use kalq_engine::arrow::array::{Array, ArrayRef, Float64Array, Int64Array, RecordBatch};
use kalq_engine::arrow::compute::cast;
use kalq_engine::arrow::datatypes::DataType;
use kalq_engine::vscalar::{ArrowFunctionSignature, VArrowScalar};
use kalq_engine::{ConnRef, DbConn};
use kalq_plugins::{PluginRegistry, ValueType};
use std::sync::{Arc, RwLock};

struct Binding {
    registry: Option<Arc<PluginRegistry>>,
    plugin: String,
    function: String,
    args: Vec<ValueType>,
    returns: ValueType,
}

#[derive(Default, Clone)]
pub struct UdfState(Arc<RwLock<Option<Binding>>>);

impl UdfState {
    pub(crate) fn disable(&self) {
        if let Ok(mut binding) = self.0.write() {
            if let Some(b) = binding.as_mut() {
                b.registry = None;
            }
        }
    }
}

/// `N` arguments; bit `j` of `MASK` set = argument `j` is BIGINT (else DOUBLE).
pub struct Udf<const N: usize, const MASK: u32, const RET_I64: bool>;

fn dtype(i64_: bool) -> DataType {
    if i64_ {
        DataType::Int64
    } else {
        DataType::Float64
    }
}

impl<const N: usize, const MASK: u32, const RET_I64: bool> VArrowScalar for Udf<N, MASK, RET_I64> {
    type State = UdfState;

    fn invoke(
        state: &Self::State,
        input: RecordBatch,
    ) -> Result<ArrayRef, Box<dyn std::error::Error>> {
        let guard = state.0.read().map_err(|_| "plugin lock poisoned")?;
        let b = guard
            .as_ref()
            .ok_or("plugin function is disabled or uninstalled")?;
        let signature = format!(
            "Plugin '{}': expected {}({:?}) -> {:?}",
            b.plugin, b.function, b.args, b.returns
        );
        let registry = b
            .registry
            .as_ref()
            .ok_or_else(|| format!("{signature}: plugin is disabled or uninstalled"))?;
        let rows = input.num_rows();
        let mut valid = vec![true; rows];
        let mut cols: Vec<ArrayRef> = Vec::with_capacity(N);
        for (j, col) in input.columns().iter().enumerate() {
            let want = dtype(matches!(b.args[j], ValueType::I64));
            let col =
                cast(col, &want).map_err(|e| format!("{signature}: argument {}: {e}", j + 1))?;
            if let Some(nulls) = col.nulls() {
                for (i, v) in valid.iter_mut().enumerate() {
                    if nulls.is_null(i) {
                        *v = false;
                    }
                }
            }
            let dense: ArrayRef = match want {
                DataType::Int64 => {
                    let a = col
                        .as_any()
                        .downcast_ref::<Int64Array>()
                        .ok_or("bad i64 column")?;
                    Arc::new(Int64Array::from_iter_values((0..rows).map(|i| {
                        if a.is_null(i) {
                            0
                        } else {
                            a.value(i)
                        }
                    })))
                }
                _ => {
                    let a = col
                        .as_any()
                        .downcast_ref::<Float64Array>()
                        .ok_or("bad f64 column")?;
                    Arc::new(Float64Array::from_iter_values((0..rows).map(|i| {
                        if a.is_null(i) {
                            0.0
                        } else {
                            a.value(i)
                        }
                    })))
                }
            };
            cols.push(dense);
        }
        let out = registry
            .call(&b.plugin, &b.function, &cols)
            .map_err(|e| format!("{signature}: {e:#}"))?;
        let any_null = valid.iter().any(|v| !v);
        if !any_null {
            return Ok(out);
        }
        let masked: ArrayRef = match b.returns {
            ValueType::I64 => {
                let a = out
                    .as_any()
                    .downcast_ref::<Int64Array>()
                    .ok_or("bad i64 result")?;
                Arc::new(Int64Array::from_iter(
                    (0..rows).map(|i| valid[i].then(|| a.value(i))),
                ))
            }
            _ => {
                let a = out
                    .as_any()
                    .downcast_ref::<Float64Array>()
                    .ok_or("bad f64 result")?;
                Arc::new(Float64Array::from_iter(
                    (0..rows).map(|i| valid[i].then(|| a.value(i))),
                ))
            }
        };
        Ok(masked)
    }

    fn signatures() -> Vec<ArrowFunctionSignature> {
        vec![ArrowFunctionSignature::exact(
            (0..N).map(|j| dtype(MASK >> j & 1 == 1)).collect(),
            dtype(RET_I64),
        )]
    }
}

fn reg<const N: usize, const M: u32, const R: bool>(
    conn: &ConnRef<'_>,
    name: &str,
    state: &UdfState,
) -> kalq_engine::DbResult<()> {
    conn.register_scalar_function_with_state::<Udf<N, M, R>>(name, state)
}

macro_rules! dispatch {
    ($conn:expr, $name:expr, $state:expr, $n:expr, $m:expr, $r:expr;
     $( ($N:literal, [$($M:literal),*]) ),* ) => {
        match ($n, $m, $r) {
            $( $(
                ($N, $M, true) => reg::<$N, $M, true>($conn, $name, $state),
                ($N, $M, false) => reg::<$N, $M, false>($conn, $name, $state),
            )* )*
            _ => unreachable!("shape validated by the caller"),
        }
    };
}

/// Register one plugin function as a DuckDB scalar function (1 to 4 numeric arguments).
pub fn register_function(
    conn: &ConnRef<'_>,
    registry: &Arc<PluginRegistry>,
    plugin: &str,
    function: &kalq_plugins::Function,
    existing: Option<&UdfState>,
) -> Result<UdfState, String> {
    let n = function.args.len();
    if !(1..=4).contains(&n) {
        return Err(format!(
            "{}: only 1-4 arguments are supported in SQL",
            function.name
        ));
    }
    let numeric = |t: &ValueType| matches!(t, ValueType::F64 | ValueType::I64);
    if !function.args.iter().all(numeric) || !numeric(&function.returns) {
        return Err(format!(
            "{}: only numeric (f64/i64) signatures are supported",
            function.name
        ));
    }
    let mask: u32 = function
        .args
        .iter()
        .enumerate()
        .map(|(j, t)| u32::from(matches!(t, ValueType::I64)) << j)
        .sum();
    let ret = matches!(function.returns, ValueType::I64);
    let state = existing.cloned().unwrap_or_default();
    if let Some(b) = state.0.read().map_err(|_| "plugin lock poisoned")?.as_ref() {
        if b.plugin != plugin || b.args != function.args || b.returns != function.returns {
            return Err(format!(
                "{} conflicts with a previously registered plugin signature",
                function.name
            ));
        }
    }
    *state.0.write().map_err(|_| "plugin lock poisoned")? = Some(Binding {
        registry: Some(registry.clone()),
        plugin: plugin.to_string(),
        function: function.name.clone(),
        args: function.args.clone(),
        returns: function.returns.clone(),
    });
    if existing.is_some() {
        return Ok(state);
    }
    dispatch!(conn, &function.name, &state, n, mask, ret;
        (1, [0, 1]),
        (2, [0, 1, 2, 3]),
        (3, [0, 1, 2, 3, 4, 5, 6, 7]),
        (4, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]))
    .map_err(|e| format!("{}: {e}", function.name))?;
    Ok(state)
}
