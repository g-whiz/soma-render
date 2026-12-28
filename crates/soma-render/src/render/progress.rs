use std::fmt;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::PASS;
use super::problems::Short;
use crate::{Error, ErrorKind, Result};

/// A switch that stops [`Render::render_pass`](super::Render::render_pass) from
/// another place, such as another thread or the handler of a signal.
///
/// Every clone is the same switch. A token stays cancelled, so make a new one to
/// continue a render after it was cancelled.
///
/// # Examples
///
/// ```
/// use soma_render::render::CancelToken;
///
/// let token = CancelToken::new();
/// let other = token.clone();
/// std::thread::spawn(move || other.cancel()).join().unwrap();
/// assert!(token.is_cancelled());
/// ```
#[derive(Clone, Debug, Default)]
pub struct CancelToken {
    is_cancelled: Arc<AtomicBool>,
}

impl CancelToken {
    /// Creates a token that is not cancelled.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks every pass that uses the token, or a clone of it, to stop.
    pub fn cancel(&self) {
        self.is_cancelled.store(true, Ordering::Relaxed);
    }

    /// Returns whether [`CancelToken::cancel`] was called on the token or on a
    /// clone of it.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.is_cancelled.load(Ordering::Relaxed)
    }
}

/// What a call of [`Render::render_pass`](super::Render::render_pass) did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PassStatus {
    /// The call rendered one more pass.
    Added {
        /// The number of samples of each pixel, which is the number of rays
        /// from the camera, in all passes so far.
        samples: u32,
    },
    /// The image was complete before the call, which did nothing.
    Finished,
    /// The [`CancelToken`] was cancelled before the pass was complete.
    ///
    /// The image is the same as before the call. A token stays cancelled, so
    /// every further call with it gives this status again. A loop that waits
    /// only for [`PassStatus::Finished`] would therefore never end.
    Cancelled,
}

/// A problem that does not stop a render, from [`Render::warnings`](super::Render::warnings).
///
/// Its text says what is wrong with the image.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Warning {
    /// The render uses [`ColorMode::Rgb`](super::ColorMode::Rgb), which shows
    /// glass without its dispersion.
    ///
    /// Dispersion bends each wavelength by another angle, and red, green, and
    /// blue have no wavelengths. The glass has its refractive index at 587.6
    /// nanometres for all colours. A render with
    /// [`ColorMode::Spectral`](super::ColorMode::Spectral) shows the dispersion.
    IgnoredDispersion {
        /// The number of materials with dispersion on visible instances.
        count: usize,
    },
    /// The Radiance HDR file of a dome light has an exposure other than 1, which
    /// the renderer does not apply.
    ///
    /// The values in such a file are the light of the scene times the exposure.
    /// The renderer uses them as they are, like the image reader of `OpenUSD`.
    /// Divide [`Emission::scale`](crate::scene::Emission::scale)
    /// by the exposure to get the original light.
    IgnoredExposure {
        /// The name of the image.
        image: Arc<str>,
        /// The product of the `EXPOSURE` lines of the file.
        exposure: f32,
    },
    /// The images of the dome lights hold negative numbers, which count as 0.
    ///
    /// A program that sharpens or resizes an image can leave such numbers.
    NegativeDomeValues {
        /// The number of these values, of which each pixel has three.
        count: u64,
    },
    /// Some samples were infinite, not a number, or above 10^30.
    ///
    /// They count as black, so their pixels are darker than they should be.
    /// [`Channel::Invalid`](super::Channel::Invalid) shows which pixels have them.
    InvalidSamples {
        /// The number of these samples in the whole image.
        count: u64,
    },
    /// The path tracer renders a scene without any light, so the image is black.
    ///
    /// The scene has no [`Light`](crate::scene::Light), and no visible instance
    /// has a material that emits light. A view of the debug kernel shows the
    /// surfaces of such a scene.
    NoLight,
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoLight => {
                f.write_str("the scene has no light and no surface that emits light, so the image is black")
            }
            Self::IgnoredDispersion { count: 1 } => f.write_str(
                "1 material has a dispersion that an RGB render does not show, and a spectral render shows it",
            ),
            Self::IgnoredDispersion { count } => write!(
                f,
                "{count} materials have a dispersion that an RGB render does not show, and a spectral render shows it"
            ),
            Self::IgnoredExposure { image, exposure } => write!(
                f,
                "the image {:?} of a dome light has the exposure {exposure}, which the renderer does not apply",
                Short(image)
            ),
            Self::NegativeDomeValues { count: 1 } => f.write_str(
                "the images of the dome lights have 1 negative value, which counts as 0",
            ),
            Self::NegativeDomeValues { count } => write!(
                f,
                "the images of the dome lights have {count} negative values, which count as 0"
            ),
            Self::InvalidSamples { count: 1 } => f.write_str(
                "1 sample was infinite, not a number, or above 10^30 and counts as black, so its pixel is too dark",
            ),
            Self::InvalidSamples { count } => write!(
                f,
                "{count} samples were infinite, not a number, or above 10^30 and count as black, so their pixels are too dark"
            ),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Progress {
    Complete { passes: u32 },
    Failed(ErrorKind),
}

impl Progress {
    pub(super) fn advance(
        &mut self,
        pass_count: NonZeroU32,
        run_pass: impl FnOnce(u32) -> std::result::Result<(), Stop>,
    ) -> Result<PassStatus> {
        let complete = match *self {
            Self::Complete { passes } => passes,
            Self::Failed(kind) => return Err(earlier_failure(kind, PASS)),
        };
        if complete >= pass_count.get() {
            return Ok(PassStatus::Finished);
        }
        match run_pass(complete) {
            Ok(()) => {
                let samples = complete + 1;
                *self = Self::Complete { passes: samples };
                Ok(PassStatus::Added { samples })
            }
            Err(Stop::Cancelled) => Ok(PassStatus::Cancelled),
            Err(Stop::Failed(error)) => {
                *self = Self::Failed(error.kind());
                Err(error)
            }
        }
    }

    pub(super) fn complete_passes(self, operation: &'static str) -> Result<u32> {
        match self {
            Self::Complete { passes: 0 } => {
                let problem = "no pass is complete";
                Err(Error::new(ErrorKind::NoCompletePass, operation, problem))
            }
            Self::Complete { passes } => Ok(passes),
            Self::Failed(kind) => Err(earlier_failure(kind, operation)),
        }
    }
}

#[derive(Debug)]
pub(super) enum Stop {
    Cancelled,
    Failed(Error),
}

impl From<Error> for Stop {
    fn from(error: Error) -> Self {
        Self::Failed(error)
    }
}

fn earlier_failure(kind: ErrorKind, operation: &'static str) -> Error {
    Error::new(kind, operation, "an earlier pass of this render failed")
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use super::{CancelToken, PassStatus, Progress, Stop, Warning};
    use crate::{Error, ErrorKind};

    #[test]
    fn advance_repeats_the_kind_of_a_failure_without_another_pass() {
        let mut progress = Progress::Complete { passes: 0 };
        let failed = Error::new(ErrorKind::Shader, "test", "it failed");
        let error = progress
            .advance(NonZeroU32::MIN, |_| Err(Stop::Failed(failed)))
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Shader);
        let error = progress
            .advance(NonZeroU32::MIN, |_| panic!("a pass ran"))
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Shader);
    }

    #[test]
    fn advance_numbers_the_passes_and_is_finished_after_the_last_one() {
        let count = NonZeroU32::new(3).unwrap();
        let mut progress = Progress::Complete { passes: 0 };
        for sample in 0..3 {
            let mut seen = None;
            let run = |sample| {
                seen = Some(sample);
                Ok(())
            };
            let status = progress.advance(count, run).unwrap();
            let samples = sample + 1;
            assert_eq!(status, PassStatus::Added { samples });
            assert_eq!(seen, Some(sample));
        }
        let status = progress.advance(count, |_| panic!("a pass ran")).unwrap();
        assert_eq!(status, PassStatus::Finished);
    }

    #[test]
    fn advance_repeats_a_pass_that_was_cancelled() {
        let count = NonZeroU32::new(2).unwrap();
        let mut progress = Progress::Complete { passes: 1 };
        for _ in 0..2 {
            let run = |sample| {
                assert_eq!(sample, 1);
                Err(Stop::Cancelled)
            };
            let status = progress.advance(count, run).unwrap();
            assert_eq!(status, PassStatus::Cancelled);
            assert_eq!(progress.complete_passes("test").unwrap(), 1);
        }
        let status = progress.advance(count, |_| Ok(())).unwrap();
        assert_eq!(status, PassStatus::Added { samples: 2 });
    }

    #[test]
    fn a_clone_of_a_token_cancels_the_same_passes() {
        let token = CancelToken::new();
        let other = token.clone();
        assert!(!token.is_cancelled());
        std::thread::spawn(move || other.cancel()).join().unwrap();
        assert!(token.is_cancelled());
        assert!(!CancelToken::default().is_cancelled());
    }

    #[test]
    fn a_warning_says_how_many_samples_were_replaced() {
        let one = Warning::InvalidSamples { count: 1 }.to_string();
        let many = Warning::InvalidSamples { count: 23 }.to_string();
        assert!(one.starts_with("1 sample was "), "{one}");
        assert!(many.starts_with("23 samples were "), "{many}");
    }

    #[test]
    fn a_warning_says_how_many_materials_lose_their_dispersion() {
        let one = Warning::IgnoredDispersion { count: 1 }.to_string();
        let many = Warning::IgnoredDispersion { count: 3 }.to_string();
        assert!(one.starts_with("1 material has "), "{one}");
        assert!(many.starts_with("3 materials have "), "{many}");
    }

    #[test]
    fn a_warning_says_what_is_wrong_with_the_image_of_a_dome() {
        for (warning, text) in [
            (
                Warning::NegativeDomeValues { count: 1 },
                "the images of the dome lights have 1 negative value, which counts as 0",
            ),
            (
                Warning::NegativeDomeValues { count: 23 },
                "the images of the dome lights have 23 negative values, which count as 0",
            ),
            (
                Warning::IgnoredExposure {
                    image: "sky.hdr".into(),
                    exposure: 0.25,
                },
                r#"the image "sky.hdr" of a dome light has the exposure 0.25, which the renderer does not apply"#,
            ),
        ] {
            assert_eq!(warning.to_string(), text);
        }
    }
}
