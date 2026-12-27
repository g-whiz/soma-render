//! The command-line tool of the path tracer Soma Render.

use std::error::Error as StdError;
use std::fmt;
use std::io::{self, Write as _};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::builder::{PossibleValuesParser, TypedValueParser};
use clap::{Parser, Subcommand};
use soma_render::ErrorKind;
use soma_render::gpu::AdapterKind;

use interrupt::Interrupts;

mod check;
mod interrupt;
mod kernel;
mod progress;
mod render;
mod scene;

/// Render scenes with the path tracer Soma Render
#[derive(Parser)]
#[command(name = "soma")]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the name of each GPU on a line of its own, and mark software renderers
    Devices,
    /// Read a scene, translate its materials and lights, and compile the shaders with the node files, without a GPU
    ///
    /// It does not check the cameras or whether a GPU accepts the shaders.
    Check(check::CheckArguments),
    /// Render a USD scene to an EXR file
    Render(Box<render::RenderArguments>),
}

#[derive(Debug)]
enum Failure {
    Renderer(soma_render::Error),
    Scene(soma_render_usd::Error),
    SoftwareRenderer(String),
    Usage(String),
    Output(io::Error),
    Preview {
        output: PathBuf,
        error: soma_render::Error,
    },
}

impl Failure {
    fn exit_status(&self) -> u8 {
        match self {
            Self::Renderer(error) | Self::Preview { output: _, error } => exit_status(error.kind()),
            Self::Scene(error) if error.kind() == soma_render_usd::ErrorKind::InvalidOptions => 2,
            Self::Scene(_) => 1,
            Self::SoftwareRenderer(_) => 3,
            Self::Usage(_) => 2,
            Self::Output(_) => 4,
        }
    }
}

fn exit_status(kind: ErrorKind) -> u8 {
    match kind {
        ErrorKind::InvalidRenderTarget
        | ErrorKind::UnknownNode
        | ErrorKind::NodeAlreadyReplaced => 2,
        ErrorKind::NoGpu
        | ErrorKind::GpuUnsupported
        | ErrorKind::OutOfGpuMemory
        | ErrorKind::GpuFailure => 3,
        ErrorKind::TemporaryFiles | ErrorKind::Output => 4,
        ErrorKind::Shader => 5,
        _ => 1,
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Renderer(error) => error.fmt(f),
            Self::Scene(error) => error.fmt(f),
            Self::SoftwareRenderer(name) => write!(
                f,
                "the default GPU `{name}` is a software renderer, which is slow, so name it with --adapter to use it"
            ),
            Self::Usage(problem) => f.write_str(problem),
            Self::Output(_) => f.write_str("cannot write to standard output"),
            Self::Preview { output, error: _ } => write!(
                f,
                "the image was written to {:?}, but the preview was not",
                output.to_string_lossy()
            ),
        }
    }
}

impl StdError for Failure {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Renderer(error) => error.source(),
            Self::Scene(error) => error.source(),
            Self::SoftwareRenderer(_) | Self::Usage(_) => None,
            Self::Output(error) => Some(error),
            Self::Preview { output: _, error } => Some(error),
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(status) => status,
        Err(failure) => {
            #[expect(
                let_underscore_drop,
                clippy::let_underscore_must_use,
                reason = "a failed write to standard error has no other stream to be reported on"
            )]
            let _ = report(&mut io::stderr().lock(), &failure);
            ExitCode::from(failure.exit_status())
        }
    }
}

fn run() -> Result<ExitCode, Failure> {
    let arguments = match Arguments::try_parse() {
        Ok(arguments) => arguments,
        Err(message) => return print_message(&message),
    };
    match arguments.command {
        Command::Devices => devices()?,
        Command::Check(arguments) => {
            watch(&Interrupts::default());
            check::check(&arguments)?;
        }
        Command::Render(arguments) => {
            let interrupts = Interrupts::default();
            watch(&interrupts);
            return render::render(*arguments, &interrupts);
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn watch(interrupts: &Interrupts) {
    if let Err(error) = interrupts.watch() {
        note(&format!(
            "warning: an interrupt can end the program without an image, because it cannot be handled: {error}"
        ));
    }
}

fn note(line: &str) {
    ignore_failure(writeln!(io::stderr().lock(), "{line}"));
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "the function takes the result so that a caller cannot use it"
)]
fn ignore_failure(written: io::Result<()>) {
    #[expect(
        let_underscore_drop,
        clippy::let_underscore_must_use,
        reason = "a failed write to standard error has no other stream to be reported on"
    )]
    let _ = written;
}

fn print_message(message: &clap::Error) -> Result<ExitCode, Failure> {
    let printed = message.print().and_then(|()| io::stdout().flush());
    if message.use_stderr() {
        return Ok(ExitCode::from(2));
    }
    printed.map_err(Failure::Output)?;
    Ok(ExitCode::SUCCESS)
}

fn named<T: Copy + Send + Sync + 'static>(
    values: impl IntoIterator<Item = (&'static str, T)>,
) -> impl TypedValueParser<Value = T> {
    let values: Vec<(&str, T)> = values.into_iter().collect();
    let names: Vec<&str> = values.iter().map(|&(name, _)| name).collect();
    PossibleValuesParser::new(names).try_map(move |name| {
        let mut values = values.iter();
        values
            .find(|(known, _)| *known == name)
            .map(|&(_, value)| value)
            .ok_or("nothing has this name")
    })
}

fn devices() -> Result<(), Failure> {
    let adapters = soma_render::gpu::adapters().map_err(Failure::Renderer)?;
    let mut output = io::stdout().lock();
    for adapter in adapters {
        let label = match adapter.kind {
            AdapterKind::Hardware => "",
            AdapterKind::Software => " (software renderer)",
        };
        writeln!(output, "{}{label}", adapter.name).map_err(Failure::Output)?;
    }
    output.flush().map_err(Failure::Output)
}

fn report(output: &mut impl io::Write, failure: &Failure) -> io::Result<()> {
    writeln!(output, "error: {failure}")?;
    let mut source = failure.source();
    while let Some(error) = source {
        writeln!(output, "caused by: {error}")?;
        source = error.source();
    }
    if let Failure::SoftwareRenderer(_) = failure {
        writeln!(
            output,
            "hint: the driver of a hardware GPU may not have loaded"
        )?;
    }
    if let Failure::Scene(error) = failure {
        scene::write_diagnostics(output, error.diagnostics(), error.dropped())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io;

    use soma_render::ErrorKind;
    use soma_render::output::check_output_path;

    use super::{Failure, exit_status, report};

    #[test]
    fn exit_status_tells_the_causes_of_a_failure_apart() {
        for (kind, status) in [
            (ErrorKind::InvalidValue, 1),
            (ErrorKind::InvalidTopology, 1),
            (ErrorKind::InvalidGraph, 1),
            (ErrorKind::MaterialCountMismatch, 1),
            (ErrorKind::UnknownIdentifier, 1),
            (ErrorKind::StillReferenced, 1),
            (ErrorKind::TooLarge, 1),
            (ErrorKind::InvalidNode, 1),
            (ErrorKind::SceneTooLarge, 1),
            (ErrorKind::UnsupportedMaterial, 1),
            (ErrorKind::UnsupportedLight, 1),
            (ErrorKind::InvalidRenderTarget, 2),
            (ErrorKind::UnknownNode, 2),
            (ErrorKind::NodeAlreadyReplaced, 2),
            (ErrorKind::NoGpu, 3),
            (ErrorKind::OutOfGpuMemory, 3),
            (ErrorKind::GpuUnsupported, 3),
            (ErrorKind::GpuFailure, 3),
            (ErrorKind::TemporaryFiles, 4),
            (ErrorKind::Output, 4),
            (ErrorKind::Shader, 5),
        ] {
            assert_eq!(exit_status(kind), status, "{kind:?}");
        }
        let output = Failure::Output(io::Error::other("the disk is full"));
        assert_eq!(output.exit_status(), 4);
        assert_eq!(Failure::Usage("no camera".into()).exit_status(), 2);
        assert_eq!(
            Failure::SoftwareRenderer("llvmpipe".into()).exit_status(),
            3
        );
    }

    #[test]
    fn report_gives_a_hint_about_the_driver_after_the_error() {
        let mut output = Vec::new();
        report(&mut output, &Failure::SoftwareRenderer("llvmpipe".into())).unwrap();
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "error: the default GPU `llvmpipe` is a software renderer, which is slow, so name it with --adapter to use it\n\
             hint: the driver of a hardware GPU may not have loaded\n"
        );
    }

    #[test]
    fn report_says_that_the_image_exists_when_only_the_preview_failed() {
        let failure = Failure::Preview {
            output: "/tmp/image.exr".into(),
            error: check_output_path("").unwrap_err(),
        };
        let mut output = Vec::new();
        report(&mut output, &failure).unwrap();
        assert_eq!(failure.exit_status(), 4);
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "error: the image was written to \"/tmp/image.exr\", but the preview was not\n\
             caused by: cannot write the image: the file \"\" cannot be written\n\
             caused by: the path does not end in a file name\n"
        );
    }

    #[test]
    fn report_prints_every_cause_on_a_line_of_its_own() {
        let mut output = Vec::new();
        let disk = Failure::Output(io::Error::other("the disk is full"));
        let nested = Failure::Output(io::Error::other(disk));

        report(&mut output, &nested).unwrap();

        assert_eq!(
            String::from_utf8(output).unwrap(),
            "error: cannot write to standard output\n\
             caused by: cannot write to standard output\n\
             caused by: the disk is full\n"
        );
    }
}
