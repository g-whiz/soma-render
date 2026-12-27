use std::error::Error as StdError;
use std::fmt::{self, Write as _};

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
    /// No graphics processing unit (GPU) matches the request, or none was
    /// found, because the machine has none or because its driver does not load.
    NoGpu,
    /// The GPU lacks a feature that the renderer needs.
    GpuUnsupported,
    /// The GPU does not provide the memory that the scene and the image need.
    OutOfGpuMemory,
    /// The GPU or its driver failed in a way that no other kind describes.
    GpuFailure,
    /// The scene has more instances, points, triangles, or other data of one
    /// kind than a GPU can address.
    SceneTooLarge,
    /// The camera, the size, the region, the number of samples, the number of
    /// wavelengths, or the view of the image to render is not usable.
    InvalidRenderTarget,
    /// The image was read before the first pass was complete.
    NoCompletePass,
    /// A material has a node, an input, or a connection that the renderer does
    /// not support.
    UnsupportedMaterial,
    /// A light has a shape that the renderer does not support.
    UnsupportedLight,
    /// The image of a light is damaged, too large, or in a format that the
    /// renderer does not read.
    InvalidImage,
    /// The renderer cannot write its Slang files to a temporary directory.
    TemporaryFiles,
    /// The path, the type name, or the code of a Slang file from a user is
    /// not usable.
    InvalidNode,
    /// No node with this name can be replaced.
    UnknownNode,
    /// The node was already replaced by another file.
    NodeAlreadyReplaced,
    /// A shader of the renderer does not compile, which is a defect of this
    /// crate.
    Shader,
    /// An image file cannot be written.
    Output,
}

/// The error type of every fallible function of this crate.
///
/// Call [`Error::kind`] to handle a failure in code, and print the error to
/// show it to a person. When another library or the system reported the cause,
/// [`source`](StdError::source) returns an error that holds its text.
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
    detail: Box<str>,
    shader_log: Option<Box<str>>,
    source: Option<Cause>,
}

#[derive(Debug)]
struct Cause {
    text: String,
    source: Option<Box<Self>>,
}

impl Cause {
    fn new(error: &(dyn StdError + 'static)) -> Self {
        Self {
            text: error.to_string(),
            source: error.source().map(|source| Box::new(Self::new(source))),
        }
    }
}

impl fmt::Display for Cause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", Escaped(&self.text))
    }
}

impl StdError for Cause {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        let source = self.source.as_deref()?;
        Some(source)
    }
}

struct Escaped<'a>(&'a str);

impl fmt::Display for Escaped<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for character in self.0.chars() {
            let is_layout = matches!(character, '\n' | '\t');
            if !is_layout && (character.is_control() || changes_text_direction(character)) {
                write!(f, "{}", character.escape_default())?;
            } else {
                f.write_char(character)?;
            }
        }
        Ok(())
    }
}

fn changes_text_direction(character: char) -> bool {
    matches!(
        character,
        '\u{61c}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}'
    )
}

impl Error {
    pub(crate) fn new(kind: ErrorKind, operation: &'static str, detail: impl Into<String>) -> Self {
        Self {
            kind,
            operation,
            detail: detail.into().into_boxed_str(),
            shader_log: None,
            source: None,
        }
    }

    pub(crate) fn caused_by(mut self, error: &(dyn StdError + 'static)) -> Self {
        self.source = Some(Cause::new(error));
        self
    }

    pub(crate) fn with_shader_log(mut self, log: &str) -> Self {
        self.shader_log = (!log.is_empty()).then(|| log.into());
        self
    }

    /// Returns everything that the shader compiler said, when the code of a
    /// shader is the cause.
    ///
    /// The text of the error shows the part of it that concerns the file of the
    /// user. The rest names files that the renderer generates.
    ///
    /// The log is unchanged, so it can quote control characters of the file.
    /// Escape them before you show the log in a terminal. The text of the error
    /// has them escaped already.
    #[must_use]
    pub fn shader_log(&self) -> Option<&str> {
        self.shader_log.as_deref()
    }

    /// Returns the category of this error.
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cannot {}: {}", self.operation, Escaped(&self.detail))
    }
}

impl StdError for Error {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        let source = self.source.as_ref()?;
        Some(source)
    }
}

/// The result type of every fallible function of this crate.
pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn require(is_met: bool, operation: &'static str, problem: &str) -> Result<()> {
    if is_met {
        Ok(())
    } else {
        Err(Error::new(ErrorKind::InvalidValue, operation, problem))
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error as StdError;

    use super::{Error, ErrorKind};

    #[test]
    fn display_escapes_control_and_direction_characters_except_lines_and_tabs() {
        let text = "a\u{1b}\u{85}\u{202e}b\n\tc\r\u{e9}";
        let escaped = "a\\u{1b}\\u{85}\\u{202e}b\n\tc\\r\u{e9}";
        let error = Error::new(ErrorKind::Shader, "load", text)
            .caused_by(&std::io::Error::other(text))
            .with_shader_log(text);
        assert_eq!(error.to_string(), format!("cannot load: {escaped}"));
        assert_eq!(error.source().unwrap().to_string(), escaped);
        assert_eq!(error.shader_log(), Some(text));
    }

    #[test]
    fn caused_by_keeps_the_text_of_every_source() {
        let inner = Error::new(ErrorKind::GpuFailure, "wait", "the device is lost")
            .caused_by(&std::io::Error::other("the cable is loose"));
        let outer = Error::new(ErrorKind::Shader, "load", "it is broken").caused_by(&inner);

        let first = outer.source().unwrap();
        let second = first.source().unwrap();

        assert_eq!(outer.to_string(), "cannot load: it is broken");
        assert_eq!(first.to_string(), "cannot wait: the device is lost");
        assert_eq!(second.to_string(), "the cable is loose");
        assert!(second.source().is_none());
    }
}
