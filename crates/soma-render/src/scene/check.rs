pub(crate) fn is_positive(value: impl Into<f64>) -> bool {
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
pub(crate) fn to_index(value: u32) -> usize {
    usize::try_from(value).expect("internal error: a usize holds every u32")
}

pub(crate) fn to_u64(count: usize) -> u64 {
    u64::try_from(count).unwrap_or(u64::MAX)
}
