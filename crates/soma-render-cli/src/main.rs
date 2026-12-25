//! The command-line tool of the path tracer Soma Render.

use std::error::Error as StdError;
use std::fmt;
use std::io::{self, Write as _};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use soma_render::ErrorKind;

/// Render scenes with the path tracer Soma Render
#[derive(Parser)]
#[command(name = "soma")]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the name of each GPU on a line of its own
    Devices,
}

#[derive(Debug)]
enum Failure {
    Renderer(soma_render::Error),
    Output(io::Error),
}

impl Failure {
    fn exit_status(&self) -> u8 {
        match self {
            Self::Renderer(error) => exit_status(error.kind()),
            Self::Output(_) => 4,
        }
    }
}

fn exit_status(kind: ErrorKind) -> u8 {
    match kind {
        ErrorKind::NoGpu | ErrorKind::GpuUnsupported | ErrorKind::GpuFailure => 3,
        ErrorKind::TemporaryFiles => 4,
        ErrorKind::Shader => 5,
        _ => 1,
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Renderer(error) => error.fmt(f),
            Self::Output(_) => f.write_str("cannot write to standard output"),
        }
    }
}

impl StdError for Failure {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Renderer(error) => error.source(),
            Self::Output(error) => Some(error),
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
    }
    Ok(ExitCode::SUCCESS)
}

fn print_message(message: &clap::Error) -> Result<ExitCode, Failure> {
    let printed = message.print().and_then(|()| io::stdout().flush());
    if !message.use_stderr() {
        printed.map_err(Failure::Output)?;
    }
    Ok(ExitCode::from(
        u8::try_from(message.exit_code()).unwrap_or(2),
    ))
}

fn devices() -> Result<(), Failure> {
    let names = soma_render::gpu::adapter_names().map_err(Failure::Renderer)?;
    let mut output = io::stdout().lock();
    for name in names {
        writeln!(output, "{name}").map_err(Failure::Output)?;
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
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io;

    use soma_render::ErrorKind;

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
            (ErrorKind::NoGpu, 3),
            (ErrorKind::GpuUnsupported, 3),
            (ErrorKind::GpuFailure, 3),
            (ErrorKind::TemporaryFiles, 4),
            (ErrorKind::Shader, 5),
        ] {
            assert_eq!(exit_status(kind), status, "{kind:?}");
        }
        let output = Failure::Output(io::Error::other("the disk is full"));
        assert_eq!(output.exit_status(), 4);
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
