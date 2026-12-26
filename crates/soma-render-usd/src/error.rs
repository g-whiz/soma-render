use std::error::Error as StdError;
use std::fmt;
use std::path::PathBuf;

use crate::diagnostic::{Diagnostic, Diagnostics, DroppedDiagnostics};
use crate::text::Escaped;

/// The category of an [`Error`].
///
/// Match on this to decide how to react to a failure. The text of the error is
/// for people and can change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    /// The root file does not exist or cannot be read.
    Io,
    /// The path of the root file is not valid UTF-8.
    InvalidPath,
    /// The root file is malformed.
    Syntax,
    /// The root file is not a USD file.
    UnsupportedFormat,
    /// An entry of [`ReadOptions::asset_roots`](crate::ReadOptions::asset_roots)
    /// cannot be opened or is not a directory.
    InvalidOptions,
    /// The scene exceeds one of the [`Limits`](crate::Limits).
    LimitExceeded,
    /// A strict read found content that is broken, missing, or invalid.
    InvalidScene,
}

/// The error type of [`read_scene`](crate::read_scene).
///
/// Call [`Error::kind`] to handle a failure in code, and print the error and
/// its [`Error::diagnostics`] to show it to a person. The printed text escapes
/// control characters and the characters that change the direction of text,
/// because paths and names come from the scene file.
///
/// # Examples
///
/// ```
/// use soma_render_usd::{ErrorKind, ReadOptions, read_scene};
///
/// let result = read_scene("/tmp/no-such-directory/scene.usda", &ReadOptions::default());
/// assert_eq!(result.map_err(|error| error.kind()).err(), Some(ErrorKind::Io));
/// ```
#[derive(Debug)]
pub struct Error {
    kind: ErrorKind,
    file: PathBuf,
    problem: String,
    diagnostics: Vec<Diagnostic>,
    dropped: Option<DroppedDiagnostics>,
    source: Option<SourceText>,
}

impl Error {
    pub(crate) fn new(
        kind: ErrorKind,
        file: impl Into<PathBuf>,
        problem: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            file: file.into(),
            problem: problem.into(),
            diagnostics: Vec::new(),
            dropped: None,
            source: None,
        }
    }

    pub(crate) fn with_source(mut self, text: impl Into<Box<str>>) -> Self {
        self.source = Some(SourceText(text.into()));
        self
    }

    pub(crate) fn with_diagnostics(mut self, diagnostics: Diagnostics) -> Self {
        (self.diagnostics, self.dropped) = diagnostics.into_parts();
        self
    }

    /// Returns the category of this error.
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// Returns the problems that the reader had found before it failed.
    ///
    /// After a strict read that failed with [`ErrorKind::InvalidScene`], these
    /// are the problems of the whole scene.
    #[must_use]
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Returns how many diagnostics are missing from [`Error::diagnostics`],
    /// or [`None`] when it holds all of them.
    #[must_use]
    pub fn dropped(&self) -> Option<DroppedDiagnostics> {
        self.dropped
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "cannot read scene {}: {}",
            Escaped(&self.file.to_string_lossy()),
            Escaped(&self.problem)
        )
    }
}

impl StdError for Error {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        self.source
            .as_ref()
            .map(|source| -> &(dyn StdError + 'static) { source })
    }
}

#[derive(Debug)]
struct SourceText(Box<str>);

impl fmt::Display for SourceText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", Escaped(&self.0))
    }
}

impl StdError for SourceText {}

/// The result type of [`read_scene`](crate::read_scene).
pub type Result<T> = std::result::Result<T, Error>;
