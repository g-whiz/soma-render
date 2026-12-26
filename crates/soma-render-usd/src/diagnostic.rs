use std::fmt;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Path, PathBuf};

use crate::text::{Escaped, bounded};

/// One problem that the reader found in a scene.
///
/// Print it to show it to a person, and use the methods to react to it in
/// code. The printed text escapes control characters and the characters that
/// change the direction of text, because the names and paths in it come from the
/// scene file. The reader cuts the message, the file, and the prim after 4 KiB
/// each, and marks the cut with three dots. It cuts a name or a path that a
/// message quotes after 1 KiB, and writes three dots and the full length after
/// it, so that the end of the message remains.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    kind: DiagnosticKind,
    message: String,
    file: Option<PathBuf>,
    position: Option<TextPosition>,
    prim: Option<String>,
}

/// The number of diagnostics that the reader did not keep.
///
/// The reader keeps no more than [`Limits::max_diagnostics`](crate::Limits::max_diagnostics).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DroppedDiagnostics {
    /// The number of diagnostics that are missing.
    pub count: NonZeroU64,
    /// The highest severity among the missing diagnostics.
    pub highest_severity: Severity,
}

/// How serious a [`Diagnostic`] is.
///
/// The order goes from the least to the most serious.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[expect(
    clippy::exhaustive_enums,
    reason = "a diagnostic either fails a strict read or does not"
)]
pub enum Severity {
    /// The scene is valid, but the reader does not use all of it.
    Warning,
    /// Content that the scene names is broken, missing, or invalid.
    Error,
}

/// A place in a text file, such as a `.usda` file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[expect(
    clippy::exhaustive_structs,
    reason = "a line and a column identify a place in a text file"
)]
pub struct TextPosition {
    /// The line, counted from 1.
    pub line: NonZeroU32,
    /// The column, counted from 1.
    pub column: NonZeroU32,
}

/// The category of a [`Diagnostic`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DiagnosticKind {
    /// A layer or an image that the scene names does not exist or cannot be
    /// read. A layer is one of the files that together describe a scene.
    MissingAsset,
    /// The reader refused to open a file, because it is outside the asset
    /// roots, is not a regular file, is inside too many nested `.usdz` packages,
    /// or exceeds one of the [`Limits`](crate::Limits).
    AssetRefused,
    /// A layer other than the root file is malformed.
    MalformedLayer,
    /// The layers of the scene do not combine, such as when prims, which are the
    /// elements in the tree of a scene, reference each other in a cycle.
    Composition,
    /// A point instancer contains itself. A point instancer is a prim that draws
    /// many copies of other prims, its prototypes.
    InstancerCycle,
    /// A prim holds values that are invalid or do not fit together.
    InvalidData,
    /// A prim uses valid USD that the reader does not support.
    Unsupported,
    /// An attribute has values only at some times, and the read uses the default
    /// time. The attribute counts as not set, so a transform moves nothing and a
    /// light has the default of its schema, which is the definition of its type.
    /// Set [`ReadOptions::time`](crate::ReadOptions::time) to read the values.
    NoDefaultValue,
}

impl DiagnosticKind {
    fn severity(self) -> Severity {
        match self {
            Self::Unsupported | Self::NoDefaultValue => Severity::Warning,
            Self::MissingAsset
            | Self::AssetRefused
            | Self::MalformedLayer
            | Self::Composition
            | Self::InstancerCycle
            | Self::InvalidData => Severity::Error,
        }
    }
}

impl Diagnostic {
    pub(crate) fn new(kind: DiagnosticKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: bounded(message),
            file: None,
            position: None,
            prim: None,
        }
    }

    pub(crate) fn in_file(mut self, file: &str) -> Self {
        self.file = Some(bounded(file).into());
        self
    }

    pub(crate) fn at_position(mut self, position: Option<TextPosition>) -> Self {
        self.position = position;
        self
    }

    pub(crate) fn at_prim(mut self, prim: &str) -> Self {
        self.prim = Some(bounded(prim));
        self
    }

    pub(crate) fn summary(&self) -> String {
        match (&self.prim, &self.file) {
            (Some(prim), _) => format!("<{prim}>: {}", self.message),
            (None, Some(file)) => format!("{}: {}", file.display(), self.message),
            (None, None) => self.message.clone(),
        }
    }

    /// Returns how serious the problem is, which follows from its kind.
    #[must_use]
    pub fn severity(&self) -> Severity {
        self.kind.severity()
    }

    /// Returns the category of the problem.
    #[must_use]
    pub fn kind(&self) -> DiagnosticKind {
        self.kind
    }

    /// Returns the description of the problem, without the file and the prim.
    ///
    /// The text can hold control characters and characters that change the
    /// direction of text from the scene file. Print the diagnostic itself to get
    /// them escaped.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Returns the file with the problem, when the reader knows it.
    #[must_use]
    pub fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    /// Returns the place in the file, when the reader knows it.
    ///
    /// A syntax error in a root file in the text format has a position.
    #[must_use]
    pub fn position(&self) -> Option<TextPosition> {
        self.position
    }

    /// Returns the path of the prim with the problem, such as `/World/Chair`.
    ///
    /// A prim is one element in the tree of a USD scene. For a problem in a
    /// file that another one references, the path can be the one in that file.
    #[must_use]
    pub fn prim(&self) -> Option<&str> {
        self.prim.as_deref()
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: ", self.severity())?;
        if let Some(file) = &self.file {
            write!(f, "{}:", Escaped(&file.to_string_lossy()))?;
            if let Some(TextPosition { line, column }) = self.position {
                write!(f, "{line}:{column}:")?;
            }
            f.write_str(" ")?;
        }
        if let Some(prim) = &self.prim {
            write!(f, "<{}>: ", Escaped(prim))?;
        }
        write!(f, "{}", Escaped(&self.message))
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Warning => "warning",
            Self::Error => "error",
        })
    }
}

#[derive(Debug, Default)]
pub(crate) struct Diagnostics {
    kept: Vec<Diagnostic>,
    limit: usize,
    dropped: Option<DroppedDiagnostics>,
    error_count: u64,
    first_error: Option<Diagnostic>,
}

impl Diagnostics {
    pub(crate) fn new(limit: u32) -> Self {
        Self {
            limit: usize::try_from(limit).unwrap_or(usize::MAX),
            ..Self::default()
        }
    }

    pub(crate) fn push(&mut self, diagnostic: Diagnostic) {
        let severity = diagnostic.severity();
        if severity == Severity::Error {
            self.error_count = self.error_count.saturating_add(1);
            if self.first_error.is_none() {
                self.first_error = Some(diagnostic.clone());
            }
        }
        if self.kept.len() < self.limit {
            self.kept.push(diagnostic);
            return;
        }
        self.dropped = Some(match self.dropped {
            None => DroppedDiagnostics {
                count: NonZeroU64::MIN,
                highest_severity: severity,
            },
            Some(dropped) => DroppedDiagnostics {
                count: dropped.count.saturating_add(1),
                highest_severity: dropped.highest_severity.max(severity),
            },
        });
    }

    pub(crate) fn error_count(&self) -> u64 {
        self.error_count
    }

    pub(crate) fn first_error(&self) -> Option<&Diagnostic> {
        self.first_error.as_ref()
    }

    pub(crate) fn into_parts(self) -> (Vec<Diagnostic>, Option<DroppedDiagnostics>) {
        (self.kept, self.dropped)
    }
}

#[cfg(test)]
mod tests {
    use super::{Diagnostic, DiagnosticKind, Diagnostics, Severity, TextPosition};
    use std::num::NonZeroU32;

    fn diagnostic(kind: DiagnosticKind) -> Diagnostic {
        Diagnostic::new(kind, "problem")
    }

    #[test]
    fn display_names_the_file_the_position_and_the_prim() {
        let position = TextPosition {
            line: NonZeroU32::new(5).unwrap(),
            column: NonZeroU32::new(7).unwrap(),
        };
        let full = diagnostic(DiagnosticKind::MalformedLayer)
            .in_file("/tmp/a.usda")
            .at_position(Some(position))
            .at_prim("/World");
        assert_eq!(
            full.to_string(),
            "error: /tmp/a.usda:5:7: </World>: problem"
        );
        assert_eq!(
            diagnostic(DiagnosticKind::Unsupported).to_string(),
            "warning: problem"
        );
    }

    #[test]
    fn display_escapes_control_characters_everywhere() {
        let hostile = Diagnostic::new(DiagnosticKind::MissingAsset, "a\u{1b}[2J")
            .in_file("/tmp/\u{7}")
            .at_prim("/x\n");
        assert!(!hostile.to_string().contains(char::is_control));
        assert_eq!(hostile.message(), "a\u{1b}[2J");
    }

    #[test]
    fn push_counts_what_the_limit_drops() {
        let mut diagnostics = Diagnostics::new(1);
        diagnostics.push(diagnostic(DiagnosticKind::Unsupported));
        diagnostics.push(diagnostic(DiagnosticKind::InvalidData));
        diagnostics.push(diagnostic(DiagnosticKind::Unsupported));
        assert_eq!(diagnostics.error_count(), 1);
        let (kept, dropped) = diagnostics.into_parts();
        assert_eq!(kept.len(), 1);
        let dropped = dropped.unwrap();
        assert_eq!(dropped.count.get(), 2);
        assert_eq!(dropped.highest_severity, Severity::Error);
    }
}
