use openusd_schemas::SchemaError;

use crate::diagnostic::DiagnosticKind;
use crate::limits::LimitExceeded;
use crate::resolver::Unopened;
use crate::text::{Short, bounded, first_lines};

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
    pub(crate) fn unopened(noun: &str, path: &str, cause: Option<Unopened>) -> Self {
        let path = Short(path);
        let (kind, message) = match cause {
            None => (
                DiagnosticKind::MissingAsset,
                format!("the {noun} {path} does not exist"),
            ),
            Some(Unopened::Unreadable(error)) => (
                DiagnosticKind::MissingAsset,
                format!("the {noun} {path} cannot be read: {error}"),
            ),
            Some(Unopened::OutsideRoots) => (
                DiagnosticKind::AssetRefused,
                format!(
                    "the {noun} {path} is refused: the file is outside the asset roots, and the option asset_roots can add its directory"
                ),
            ),
            Some(Unopened::NotRegularFile) => (
                DiagnosticKind::AssetRefused,
                format!("the {noun} {path} is refused: the path does not lead to a regular file"),
            ),
            Some(Unopened::OverLimit(exceeded)) => (
                DiagnosticKind::AssetRefused,
                format!("the {noun} {path} is refused: {}", exceeded.describe()),
            ),
        };
        Self {
            kind,
            message: bounded(message),
        }
    }
}

impl Failure {
    pub(crate) fn new(kind: DiagnosticKind, message: impl Into<String>) -> Self {
        Self::Problem(Problem {
            kind,
            message: bounded(message),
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
