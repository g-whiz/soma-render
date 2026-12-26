use openusd::usdz::MAX_NESTING;
use openusd_schemas::SchemaError;

use crate::diagnostic::DiagnosticKind;
use crate::limits::LimitExceeded;
use crate::resolver::Unopened;
use crate::text::{Short, first_lines};

#[derive(Debug)]
pub(crate) enum Failure {
    Limit(LimitExceeded),
    Problem(Problem),
}

#[derive(Clone, Debug)]
pub(crate) struct Problem {
    pub(crate) kind: DiagnosticKind,
    pub(crate) message: String,
}

pub(crate) type Attempt<T> = Result<T, Failure>;

impl Problem {
    pub(crate) fn unopened(noun: &str, path: &str, cause: &Unopened) -> Self {
        let path = Short(path);
        let (kind, message) = match cause {
            Unopened::Missing => (
                DiagnosticKind::MissingAsset,
                format!("the {noun} {path} does not exist"),
            ),
            Unopened::Unreadable(error) => (
                DiagnosticKind::MissingAsset,
                format!("the {noun} {path} cannot be read: {error}"),
            ),
            Unopened::OutsideRoots => (
                DiagnosticKind::AssetRefused,
                format!(
                    "the {noun} {path} is refused: the file is outside the asset roots, and the option asset_roots can add its directory"
                ),
            ),
            Unopened::NotRegularFile => (
                DiagnosticKind::AssetRefused,
                format!("the {noun} {path} is refused: the path does not lead to a regular file"),
            ),
            Unopened::TooManyPackages => (
                DiagnosticKind::AssetRefused,
                format!(
                    "the {noun} {path} is refused: its path has more than {MAX_NESTING} packages nested in the outermost one"
                ),
            ),
            Unopened::OverLimit(exceeded) => (
                DiagnosticKind::AssetRefused,
                format!("the {noun} {path} is refused: {}", exceeded.describe()),
            ),
        };
        Self { kind, message }
    }
}

impl Failure {
    pub(crate) fn new(kind: DiagnosticKind, message: impl Into<String>) -> Self {
        Self::Problem(Problem {
            kind,
            message: message.into(),
        })
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::new(DiagnosticKind::InvalidData, message)
    }

    pub(crate) fn unsupported(message: impl Into<String>) -> Self {
        Self::new(DiagnosticKind::Unsupported, message)
    }
}

impl From<Problem> for Failure {
    fn from(problem: Problem) -> Self {
        Self::Problem(problem)
    }
}

impl From<openusd::Error> for Failure {
    fn from(error: openusd::Error) -> Self {
        Self::invalid(first_lines(&error.to_string()))
    }
}

impl From<SchemaError> for Failure {
    fn from(error: SchemaError) -> Self {
        Self::invalid(first_lines(&error.to_string()))
    }
}

impl From<openusd::sdf::PathParseError> for Failure {
    fn from(error: openusd::sdf::PathParseError) -> Self {
        Self::invalid(first_lines(&error.to_string()))
    }
}

impl From<soma_render::Error> for Failure {
    fn from(error: soma_render::Error) -> Self {
        Self::invalid(error.to_string())
    }
}
