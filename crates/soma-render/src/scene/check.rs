use crate::{Error, ErrorKind, Result};

pub(crate) fn require(is_met: bool, operation: &'static str, problem: &str) -> Result<()> {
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

const _: () = assert!(usize::BITS >= u32::BITS);

#[expect(
    clippy::expect_used,
    reason = "the assertion above stops the build on a target where a u32 does not fit"
)]
pub(super) fn to_index(value: u32) -> usize {
    usize::try_from(value).expect("internal error: a usize holds every u32")
}
