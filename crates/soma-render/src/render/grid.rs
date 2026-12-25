pub(super) const fn count(entries: u16) -> usize {
    entries as usize
}

pub(super) fn axis(entry: u16, entries: u16) -> f64 {
    f64::from(entry) / f64::from(entries - 1)
}

pub(super) fn cell(position: f64, entries: u16) -> (usize, f64) {
    let scaled = position * f64::from(entries - 1);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "every position is from zero to one, so the value is less than the number of entries"
    )]
    let index = (scaled as u16).min(entries - 2);
    (usize::from(index), scaled - f64::from(index))
}

pub(super) fn mix(low: f64, high: f64, fraction: f64) -> f64 {
    low * (1.0 - fraction) + high * fraction
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "rounding to single precision is the purpose of this function"
)]
pub(super) fn round(value: f64) -> f32 {
    value as f32
}

#[cfg(test)]
mod tests {
    use super::{axis, cell, mix};

    #[test]
    fn cell_finds_the_position_of_each_entry() {
        for entries in [2, 5, 32, 33, 64, 95] {
            for entry in 0..entries {
                let (index, fraction) = cell(axis(entry, entries), entries);
                assert!(index + 2 <= usize::from(entries), "{entry} of {entries}");
                let index = f64::from(u16::try_from(index).unwrap());
                let found = mix(index, index + 1.0, fraction);
                assert!(
                    (found - f64::from(entry)).abs() <= 1.0e-12,
                    "{entry} of {entries}: {found}"
                );
            }
        }
    }
}
