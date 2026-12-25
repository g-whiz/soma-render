use crate::Result;
use crate::error::require;

/// The time at which a scene is read from a file with animation.
///
/// A file can store a value outside any animation and also values at time
/// codes, and the two can differ. This type says which of them to use.
///
/// # Examples
///
/// ```
/// use soma_render::scene::{SceneTime, TimeCode};
///
/// let time = SceneTime::At(TimeCode::new(24.0)?);
/// assert_ne!(time, SceneTime::default());
/// # Ok::<(), soma_render::Error>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[expect(
    clippy::exhaustive_enums,
    reason = "a time either is a time code or is absent, so no other case can exist"
)]
pub enum SceneTime {
    /// The values that the file gives outside any animation.
    #[default]
    Default,
    /// The values at one time code.
    At(TimeCode),
}

/// A finite position on the time line of a scene.
///
/// The number of time codes in one second is
/// [`SceneMetadata::time_codes_per_second`](super::SceneMetadata::time_codes_per_second).
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct TimeCode(f64);

impl TimeCode {
    /// Creates a time code.
    ///
    /// Use this to choose a frame, as the example of [`SceneTime`] shows.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidValue`](crate::ErrorKind::InvalidValue) when
    /// `value` is not finite.
    pub fn new(value: f64) -> Result<Self> {
        require(
            value.is_finite(),
            "create time code",
            "the value is not finite",
        )?;
        Ok(Self(value))
    }

    /// Returns the number of this time code.
    #[must_use]
    pub fn value(self) -> f64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::TimeCode;
    use crate::ErrorKind;

    #[test]
    fn new_rejects_non_finite_values() {
        assert!(TimeCode::new(-1.5).is_ok());
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let error = TimeCode::new(value).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidValue);
        }
    }
}
