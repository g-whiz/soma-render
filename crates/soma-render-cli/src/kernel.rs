use clap::Args;
use soma_render::render::{ColorMode, Kernel, PathTracingSettings, View, WavelengthCount};

use crate::{Failure, named};

#[derive(Args)]
pub(crate) struct KernelArguments {
    /// What makes the image, which is `path` for the path tracer or `debug` for a view that shows one property of the scene [default: path]
    #[arg(
        long,
        value_name = "NAME",
        hide_possible_values = true,
        value_parser = named(kernels())
    )]
    kernel: Option<Kernel>,
    /// The type that carries light in the path tracer, which is `rgb` or `spectral` [default: spectral]
    #[arg(
        long,
        value_name = "TYPE",
        hide_possible_values = true,
        value_parser = named(color_names())
    )]
    color: Option<ColorMode>,
    /// The number of wavelengths that a sample carries together, from 1 to 8 [default: 4]
    #[arg(long, value_name = "N", value_parser = parse_wavelengths)]
    wavelengths: Option<WavelengthCount>,
}

fn kernels() -> [(&'static str, Kernel); 2] {
    [
        PathTracingSettings::default().into(),
        View::default().into(),
    ]
    .map(|kernel: Kernel| (kernel.name(), kernel))
}

pub(crate) fn needs_path_tracer(option: &str) -> Failure {
    Failure::Usage(format!(
        "{option} belongs to the path tracer, so leave out `--kernel debug` to use it"
    ))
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

impl KernelArguments {
    pub(crate) fn kernel(&self) -> Result<Kernel, Failure> {
        let default = PathTracingSettings::default();
        match self.kernel.unwrap_or(Kernel::PathTracing(default)) {
            Kernel::PathTracing(mut settings) => {
                settings.color = self.color()?;
                Ok(settings.into())
            }
            _ if self.color.is_some() => Err(needs_path_tracer("--color")),
            _ if self.wavelengths.is_some() => Err(needs_path_tracer("--wavelengths")),
            kernel => Ok(kernel),
        }
    }

    fn color(&self) -> Result<ColorMode, Failure> {
        match (self.color.unwrap_or_default(), self.wavelengths) {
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
    use soma_render::render::{ColorMode, Kernel, WavelengthCount};

    use super::parse_wavelengths;
    use crate::{Arguments, Command, Failure};

    fn color(more: &[&str]) -> Result<ColorMode, Failure> {
        let given = [&["soma", "check", "a.usda"], more].concat();
        let Command::Check(arguments) = Arguments::parse_from(given).command else {
            panic!("the command is not `check`");
        };
        arguments.kernel.color()
    }

    #[test]
    fn color_follows_the_arguments() {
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
            assert_eq!(color(more).unwrap(), expected, "{more:?}");
        }
    }

    #[test]
    fn kernel_follows_the_arguments_and_has_no_colours_without_the_path_tracer() {
        let kernel = |more: &[&str]| {
            let given = [&["soma", "check", "a.usda"], more].concat();
            let Command::Check(arguments) = Arguments::parse_from(given).command else {
                panic!("the command is not `check`");
            };
            arguments.kernel.kernel()
        };
        let Kernel::PathTracing(settings) = kernel(&["--color", "rgb"]).unwrap() else {
            panic!("the default is not the path tracer");
        };
        assert_eq!(settings.color, ColorMode::Rgb);
        assert_eq!(kernel(&["--kernel", "debug"]).unwrap(), Kernel::default());
        for option in [["--color", "rgb"], ["--wavelengths", "4"]] {
            let failure = kernel(&[&["--kernel", "debug"], &option[..]].concat()).unwrap_err();
            assert!(failure.to_string().starts_with(option[0]), "{failure}");
            assert_eq!(failure.exit_status(), 2);
        }
    }

    #[test]
    fn color_rejects_a_number_of_wavelengths_for_rgb() {
        let failure = color(&["--color", "rgb", "--wavelengths", "4"]).unwrap_err();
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
