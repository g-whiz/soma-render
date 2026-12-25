use std::error::Error as StdError;
use std::fmt;

/// The category of an [`Error`].
///
/// Match on this to decide how to react to a failure. The text of the error is
/// for people and can change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    /// A number is not finite or is outside its range, or a transform cannot
    /// be inverted.
    InvalidValue,
    /// The counts, indices, material slots, or array lengths of a mesh do not
    /// fit together.
    InvalidTopology,
    /// The names or the connections of a material graph are invalid.
    InvalidGraph,
    /// The number of materials of an object differs from the number of
    /// material slots of its mesh.
    MaterialCountMismatch,
    /// An identifier names no item in the scene.
    UnknownIdentifier,
    /// An item was removed while another item still names it.
    StillReferenced,
    /// A count or a new identifier does not fit in a [`u32`].
    TooLarge,
}

/// The error type of every fallible function of this crate.
///
/// Call [`Error::kind`] to handle a failure in code, and print the error to
/// show it to a person.
///
/// # Examples
///
/// ```
/// use soma_render::ErrorKind;
/// use soma_render::scene::TimeCode;
///
/// let result = TimeCode::new(f64::NAN);
/// assert_eq!(result.map_err(|error| error.kind()), Err(ErrorKind::InvalidValue));
/// ```
#[derive(Debug)]
pub struct Error {
    kind: ErrorKind,
    operation: &'static str,
    detail: String,
}

impl Error {
    pub(crate) fn new(kind: ErrorKind, operation: &'static str, detail: impl Into<String>) -> Self {
        Self {
            kind,
            operation,
            detail: detail.into(),
        }
    }

    /// Returns the category of this error.
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cannot {}: {}", self.operation, self.detail)
    }
}

impl StdError for Error {}

/// The result type of every fallible function of this crate.
pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn require(is_met: bool, operation: &'static str, problem: &str) -> Result<()> {
    if is_met {
        Ok(())
    } else {
        Err(Error::new(ErrorKind::InvalidValue, operation, problem))
    }
}
