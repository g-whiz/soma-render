use clap::Args;
use soma_render::render::{ColorMode, WavelengthCount};

use crate::{Failure, named};

#[derive(Args)]
pub(crate) struct ColorArguments {
    /// The type that carries light in the shaders to compile, which is `rgb` or `spectral`. With `rgb`, the check covers only what the views of `soma render` use [default: spectral]
    #[arg(
        long,
        value_name = "TYPE",
        default_value = "spectral",
        hide_default_value = true,
        hide_possible_values = true,
        value_parser = named(color_names())
    )]
    color: ColorMode,
    /// The number of wavelengths that a sample carries together, from 1 to 8 [default: 4]
    #[arg(long, value_name = "N", value_parser = parse_wavelengths)]
    wavelengths: Option<WavelengthCount>,
}

fn color_names() -> [(&'static str, ColorMode); 2] {
    let spectral = ColorMode::Spectral {
        wavelengths: WavelengthCount::default(),
    };
    [ColorMode::Rgb, spectral].map(|mode| (mode.name(), mode))
}

fn parse_wavelengths(text: &str) -> Result<WavelengthCount, String> {
    let count = text
        .parse()
        .map_err(|error: std::num::ParseIntError| error.to_string())?;
    WavelengthCount::new(count).map_err(|error| error.to_string())
}

impl ColorArguments {
    pub(crate) fn mode(&self) -> Result<ColorMode, Failure> {
        match (self.color, self.wavelengths) {
            (mode, None) => Ok(mode),
            (ColorMode::Rgb, Some(_)) => Err(Failure::Usage(
                "--wavelengths needs `--color spectral`".to_owned(),
            )),
            (ColorMode::Spectral { .. }, Some(wavelengths)) => {
                Ok(ColorMode::Spectral { wavelengths })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser as _;
    use soma_render::render::{ColorMode, WavelengthCount};

    use super::parse_wavelengths;
    use crate::{Arguments, Command, Failure};

    fn mode(more: &[&str]) -> Result<ColorMode, Failure> {
        let given = [&["soma", "check", "a.usda"], more].concat();
        let Command::Check(arguments) = Arguments::parse_from(given).command else {
            panic!("the command is not `check`");
        };
        arguments.color.mode()
    }

    #[test]
    fn mode_follows_the_arguments() {
        let spectral = |count| ColorMode::Spectral {
            wavelengths: WavelengthCount::new(count).unwrap(),
        };
        for (more, expected) in [
            ([].as_slice(), ColorMode::default()),
            (&["--color", "rgb"], ColorMode::Rgb),
            (&["--color", "spectral"], spectral(4)),
            (&["--wavelengths", "1"], spectral(1)),
            (&["--color", "spectral", "--wavelengths", "8"], spectral(8)),
        ] {
            assert_eq!(mode(more).unwrap(), expected, "{more:?}");
        }
    }

    #[test]
    fn mode_rejects_a_number_of_wavelengths_for_rgb() {
        let failure = mode(&["--color", "rgb", "--wavelengths", "4"]).unwrap_err();
        assert!(matches!(failure, Failure::Usage(_)), "{failure}");
    }

    #[test]
    fn parse_wavelengths_accepts_one_to_eight_only() {
        assert_eq!(parse_wavelengths("8").unwrap().get(), 8);
        for text in ["", "four", "0", "9", "-1", "2.5", "4294967297"] {
            assert!(parse_wavelengths(text).is_err(), "{text}");
        }
    }
}
