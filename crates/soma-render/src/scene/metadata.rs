use super::check::is_positive;
use crate::Result;
use crate::error::require;

/// The units, the up axis, and the time line of a [`Scene`](super::Scene).
///
/// The scene keeps the units and the up axis of its source and converts
/// nothing, so these fields say how to read its numbers. The
/// [crate-level documentation](crate) has an example.
#[derive(Clone, Copy, Debug, PartialEq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "callers and scene readers construct this record with a literal"
)]
pub struct SceneMetadata {
    /// The axis that points up.
    pub up_axis: UpAxis,
    /// The length of one scene unit in metres, which is above zero.
    pub metres_per_unit: f64,
    /// The number of time codes in one second, which is above zero.
    pub time_codes_per_second: f64,
    /// The first and the last time code of the animation, in this order.
    pub time_range: Option<[f64; 2]>,
}

/// The axis that points up in a scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[expect(
    clippy::exhaustive_enums,
    reason = "scene files use only these two conventions"
)]
pub enum UpAxis {
    /// The Y axis points up.
    Y,
    /// The Z axis points up.
    Z,
}

impl SceneMetadata {
    pub(super) fn check(&self) -> Result<()> {
        const OPERATION: &str = "accept scene metadata";
        require(
            is_positive(self.metres_per_unit),
            OPERATION,
            "the metres per unit are not a finite number above zero",
        )?;
        require(
            is_positive(self.time_codes_per_second),
            OPERATION,
            "the time codes per second are not a finite number above zero",
        )?;
        if let Some([start, end]) = self.time_range {
            require(
                start.is_finite() && end.is_finite() && start <= end,
                OPERATION,
                "the time range is not two finite numbers in ascending order",
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{SceneMetadata, UpAxis};
    use crate::ErrorKind;

    fn valid() -> SceneMetadata {
        SceneMetadata {
            up_axis: UpAxis::Z,
            metres_per_unit: 0.01,
            time_codes_per_second: 24.0,
            time_range: Some([1.0, 1.0]),
        }
    }

    #[test]
    fn check_rejects_each_invalid_number() {
        assert!(valid().check().is_ok());
        let mut cases = Vec::new();
        for value in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            cases.push(SceneMetadata {
                metres_per_unit: value,
                ..valid()
            });
            cases.push(SceneMetadata {
                time_codes_per_second: value,
                ..valid()
            });
        }
        for range in [
            [2.0, 1.0],
            [f64::NEG_INFINITY, 1.0],
            [1.0, f64::INFINITY],
            [f64::NAN, 1.0],
        ] {
            cases.push(SceneMetadata {
                time_range: Some(range),
                ..valid()
            });
        }
        for case in cases {
            let error = case.check().unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidValue, "{case:?}");
        }
    }
}
