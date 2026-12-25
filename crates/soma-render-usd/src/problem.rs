use openusd_schemas::SchemaError;

use crate::diagnostic::DiagnosticKind;
use crate::limits::LimitExceeded;
use crate::text::first_lines;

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
