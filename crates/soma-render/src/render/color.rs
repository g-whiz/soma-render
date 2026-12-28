use std::fmt;

use crate::{Error, ErrorKind, Result};

/// The type that carries light in the shaders.
///
/// It is fixed when the renderer compiles a shader, so a shader never has to
/// ask for it. The default is spectral with the default of
/// [`WavelengthCount`].
///
/// # Examples
///
/// ```
/// use soma_render::render::{ColorMode, WavelengthCount};
///
/// let default = ColorMode::Spectral {
///     wavelengths: WavelengthCount::new(4)?,
/// };
/// assert_eq!(ColorMode::default(), default);
/// # Ok::<(), soma_render::Error>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[expect(
    clippy::exhaustive_enums,
    reason = "a front end needs a label for each variant"
)]
pub enum ColorMode {
    /// Red, green, and blue, as linear Rec. 709 values.
    ///
    /// Linear means that the numbers are proportional to light, and Rec. 709 is
    /// the standard that defines the red, green, and blue of sRGB. Glass has no
    /// dispersion in these colours, which means that it does not split white light
    /// into a rainbow.
    Rgb,
    /// The light at a few wavelengths, which each sample draws at random from
    /// 360 to 830 nanometres.
    Spectral {
        /// The number of wavelengths that a sample carries together.
        wavelengths: WavelengthCount,
    },
}

impl ColorMode {
    /// Returns the name of the type, which is `rgb` or `spectral`.
    ///
    /// It is also the value of the attribute `soma.color` in an EXR file from
    /// [`write_exr`](crate::output::write_exr). It leaves out the number of
    /// wavelengths.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_render::render::ColorMode;
    ///
    /// assert_eq!(ColorMode::Rgb.name(), "rgb");
    /// assert_eq!(ColorMode::default().name(), "spectral");
    /// ```
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Rgb => "rgb",
            Self::Spectral { .. } => "spectral",
        }
    }

    pub(crate) fn shader_type(self) -> String {
        match self {
            Self::Rgb => "Rgb".to_owned(),
            Self::Spectral { wavelengths } => format!("Spectral<{}>", wavelengths.get()),
        }
    }
}

impl Default for ColorMode {
    fn default() -> Self {
        Self::Spectral {
            wavelengths: WavelengthCount::default(),
        }
    }
}

impl fmt::Display for ColorMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rgb => f.write_str("RGB colours"),
            Self::Spectral { wavelengths } => {
                let count = wavelengths.get();
                let noun = if count == 1 {
                    "wavelength"
                } else {
                    "wavelengths"
                };
                write!(f, "spectral colours with {count} {noun}")
            }
        }
    }
}

/// The number of wavelengths that a sample carries together, from 1 to 8.
///
/// More wavelengths give less noise in the colours and take longer. They do not
/// change the image that the samples approach. The default is 4.
///
/// # Examples
///
/// ```
/// use soma_render::ErrorKind;
/// use soma_render::render::WavelengthCount;
///
/// assert_eq!(WavelengthCount::default().get(), 4);
/// assert_eq!(WavelengthCount::new(8)?.get(), 8);
///
/// let error = WavelengthCount::new(9).map_err(|error| error.kind());
/// assert_eq!(error, Err(ErrorKind::InvalidRenderTarget));
/// # Ok::<(), soma_render::Error>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WavelengthCount(u8);

impl WavelengthCount {
    const LARGEST: u8 = 8;

    /// Creates a number of wavelengths.
    ///
    /// # Examples
    ///
    /// See the example of [`WavelengthCount`].
    ///
    /// # Errors
    ///
    /// Returns an [`Error`] of the kind [`ErrorKind::InvalidRenderTarget`] when
    /// `count` is not from 1 to 8.
    pub fn new(count: u32) -> Result<Self> {
        u8::try_from(count)
            .ok()
            .filter(|count| (1..=Self::LARGEST).contains(count))
            .map(Self)
            .ok_or_else(|| {
                Error::new(
                    ErrorKind::InvalidRenderTarget,
                    "accept the number of wavelengths",
                    format!("{count} is not from 1 to {}", Self::LARGEST),
                )
            })
    }

    /// Returns the number.
    #[must_use]
    pub fn get(self) -> u32 {
        self.0.into()
    }
}

impl Default for WavelengthCount {
    fn default() -> Self {
        Self(4)
    }
}

#[cfg(test)]
mod tests {
    use super::WavelengthCount;
    use crate::ErrorKind;

    #[test]
    fn new_accepts_one_to_eight_wavelengths() {
        for count in 1..=8 {
            assert_eq!(WavelengthCount::new(count).unwrap().get(), count);
        }
        for count in [0, 9, 256, 257, u32::MAX] {
            let error = WavelengthCount::new(count).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidRenderTarget, "{count}");
        }
    }
}
