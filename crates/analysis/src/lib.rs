#![doc = include_str!("../README.md")]
//! Slice-based numerical analysis, with finite inputs and JSON-serialisable outputs.
//! No database/runtime dependency. See each module for statistical conventions.
#![forbid(unsafe_code)]
pub mod actuarial;
pub mod montecarlo;
pub mod scientific;
pub mod stats;
use serde::Serialize;
#[derive(Debug, Clone, thiserror::Error, Serialize)]
pub enum Error {
    #[error("invalid input: {0}")]
    Invalid(String),
    #[error("numerical method failed: {0}")]
    Numerical(String),
}
pub type Result<T> = std::result::Result<T, Error>;
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Scalar {
    pub value: f64,
}
pub(crate) fn require(ok: bool, msg: &str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Error::Invalid(msg.into()))
    }
}
pub(crate) fn finite(x: &[f64], minimum: usize) -> Result<()> {
    require(
        x.len() >= minimum && x.iter().all(|v| v.is_finite()),
        "insufficient observations or non-finite input",
    )
}
pub(crate) fn scalar(value: f64) -> Result<Scalar> {
    if value.is_finite() {
        Ok(Scalar { value })
    } else {
        Err(Error::Numerical("non-finite result".into()))
    }
}

pub mod expression;
pub mod inference;
pub mod likelihood;
pub mod linalg;
pub mod quadrature;

pub mod interactive;
