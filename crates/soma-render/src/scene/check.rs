use crate::{Error, ErrorKind, Result};

pub(super) fn require(is_met: bool, operation: &'static str, problem: &str) -> Result<()> {
    if is_met {
        Ok(())
    } else {
        Err(Error::new(ErrorKind::InvalidValue, operation, problem))
    }
}

pub(super) fn is_positive(value: impl Into<f64>) -> bool {
    let value = value.into();
    value.is_finite() && value > 0.0
}

pub(super) fn is_zero_or_more(value: impl Into<f64>) -> bool {
    let value = value.into();
    value.is_finite() && value >= 0.0
}
