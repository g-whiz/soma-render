//! Replacing a node of a material by a Slang file of the user.
//!
//! A [`Node`](crate::scene::Node) is one computation in the graph of a material.
//!
//! A [`NodeFile`] names a type in a Slang file, and a [`NodeLibrary`] says which
//! node it replaces. [`Render::new`](crate::render::Render::new) takes the
//! library.
//!
//! The node that can be replaced is `ND_checkerboard_color3` of `MaterialX`, the
//! open standard for materials. Its replacement gets the inputs of the original node, applies to every material
//! that uses the node, and looks like this:
//!
//! ```slang
//! import soma.texture;
//!
//! public struct Stripes : ITexture
//! {
//!     public static C evaluate<C : IColor>(TextureInputs inputs, SurfacePoint point, C.Domain domain)
//!     {
//!         float position = point.uv.x * inputs.tiling.x - inputs.offset.x;
//!         return C.evaluate(frac(position) < 0.5 ? inputs.color1 : inputs.color2, domain);
//!     }
//! }
//! ```
//!
//! The type `C` carries light, and [`ColorMode`](crate::render::ColorMode)
//! selects it. A file can mix colours with `first.plus(second)`, `first.times(second)`,
//! `first.dividedBy(second)`, and `first.scaled(number)`, and
//! `C.constant(number)` is a grey.
//!
//! A file can also bring a spectrum of its own, as a type that implements
//! `ISpectrum`. Its method `float at(float wavelength)` takes nanometres.
//! `C.evaluateReflectance(spectrum, domain)` gives the colour of a surface with
//! that reflectance, which is white when the spectrum is 1 everywhere.
//! `C.evaluateEmission(spectrum, domain)` gives the colour of a light with that
//! spectrum. With
//! [`ColorMode::Rgb`](crate::render::ColorMode::Rgb), each call evaluates the spectrum at 95
//! wavelengths.
//!
//! # Safety of the code in a node file
//!
//! A node file is a program that runs on the GPU, so use only files that you
//! trust. The renderer reports code that does not compile and shader parameters
//! that nothing would set. It does not see a `static` buffer or texture, or a
//! `DescriptorHandle` that the file makes up, and reading one gives any value.
//! It does not stop a loop without an end, which can block the GPU until the
//! driver resets it, and it does not check the bounds of arrays or buffers. An
//! `import` or an `#include` in the file can read any file that the user can
//! read, and the text of an error can quote lines of it.

use std::path::Path;

use crate::gpu::kernel::{self, ShaderFiles};
use crate::render::{DEBUG, Kernel, path};
use crate::{Error, ErrorKind, Result};

const USE: &str = "use a node file";
const REPLACE: &str = "replace a node";

pub(crate) const CHECKERBOARD: &str = "ND_checkerboard_color3";
pub(crate) const LINK_TIME_TYPE: &str = "SceneTexture";
pub(crate) const LINK_TIME_COLOR: &str = "SceneColor";

const RESERVED_TYPE_NAMES: [&str; 4] = ["ITexture", "SceneBsdf", LINK_TIME_COLOR, LINK_TIME_TYPE];

/// The nodes that files of the user replace.
///
/// Fill one and pass it to [`Render::new`](crate::render::Render::new). An empty
/// library keeps every node as it is.
///
/// # Examples
///
/// This example reads a Slang file, so it is compiled but not run:
///
/// ```no_run
/// use soma_render::node::{NodeFile, NodeLibrary};
/// use soma_render::render::PathTracingSettings;
///
/// let mut nodes = NodeLibrary::new();
/// let stripes = NodeFile::new("/tmp/nodes/stripes.slang", "Stripes")?;
/// nodes.replace("ND_checkerboard_color3", stripes)?;
/// nodes.check(PathTracingSettings::default().into())?;
/// # Ok::<(), soma_render::Error>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct NodeLibrary {
    texture: Option<NodeFile>,
}

impl NodeLibrary {
    /// Creates a library that replaces no node.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the node `definition` by the type in `file`.
    ///
    /// This only records the replacement, and [`NodeLibrary::check`] reads the
    /// file.
    ///
    /// # Examples
    ///
    /// See the example of [`NodeLibrary`].
    ///
    /// # Errors
    ///
    /// Returns an [`Error`] of one of these kinds, and leaves the library as it
    /// was:
    ///
    /// - [`ErrorKind::UnknownNode`] when `definition` is not
    ///   `ND_checkerboard_color3`.
    /// - [`ErrorKind::NodeAlreadyReplaced`] when the library already replaces
    ///   the node.
    pub fn replace(&mut self, definition: &str, file: NodeFile) -> Result<()> {
        if definition != CHECKERBOARD {
            return Err(Error::new(
                ErrorKind::UnknownNode,
                REPLACE,
                format!(
                    "{definition:?} is not a node that a file can replace, which only `{CHECKERBOARD}` is"
                ),
            ));
        }
        if let Some(earlier) = &self.texture {
            return Err(Error::new(
                ErrorKind::NodeAlreadyReplaced,
                REPLACE,
                format!(
                    "`{CHECKERBOARD}` is already replaced by `{}` of `{}`",
                    earlier.type_name, earlier.path
                ),
            ));
        }
        self.texture = Some(file);
        Ok(())
    }

    /// Compiles the shaders of the renderer with the files of this library.
    ///
    /// Use it to find the mistakes in a file without a GPU and without a scene.
    /// [`Render::new`](crate::render::Render::new) checks the files itself, so a
    /// program that renders does not need this call.
    ///
    /// The type that carries light in a shader is fixed when the shader is
    /// compiled, and the [`ColorMode`](crate::render::ColorMode) in the settings
    /// of the path tracer selects it. A file can compile with one of these types
    /// and not with another. The debug kernel always uses
    /// [`ColorMode::Rgb`](crate::render::ColorMode::Rgb). An image of the path
    /// tracer can have channels that the debug kernel fills, so the check
    /// compiles the debug kernel for both.
    ///
    /// The check takes seconds. A driver can still refuse a shader that compiles
    /// here. The check assumes only the features that every supported GPU has, so
    /// it can also reject a file with a `__target_switch` that a GPU with more
    /// features accepts.
    ///
    /// # Examples
    ///
    /// See the example of [`NodeLibrary`].
    ///
    /// # Errors
    ///
    /// Returns an [`Error`] of one of these kinds:
    ///
    /// - [`ErrorKind::InvalidNode`] when a file cannot be read or does not
    ///   compile, when it has no public type of the given name that implements
    ///   the interface, when the renderer or Slang uses that name already, or
    ///   when the file declares a shader parameter, such as a global `uniform`
    ///   value. The text gives the line of a mistake in the file. The kind is
    ///   also this one when Slang would load a compiled module, which is a file
    ///   that ends in `.slang-module`, in place of the file or of one that it
    ///   imports, because the compiled module can be out of date. It is also
    ///   this one when the file imports a file of the user from a directory
    ///   named `soma`, such as with `import soma.noise`, because those names
    ///   belong to the renderer.
    /// - [`ErrorKind::TemporaryFiles`] when the shaders cannot be written to a
    ///   temporary directory.
    /// - [`ErrorKind::Shader`] when a shader does not compile without a file of
    ///   the user, which is a defect of this crate, when the shader compiler
    ///   does not start, or when it does not list the files that it read.
    pub fn check(&self, kernel: Kernel) -> Result<()> {
        let kernels = match kernel {
            Kernel::Debug(_) => vec![DEBUG],
            Kernel::PathTracing(settings) => vec![DEBUG, path(settings.color)],
        };
        kernel::check(&ShaderFiles::new()?, &kernels, self.texture())
    }

    pub(crate) fn texture(&self) -> Option<&NodeFile> {
        self.texture.as_ref()
    }
}

/// A type in a Slang file of the user, which implements a node.
///
/// # Examples
///
/// See the example of [`NodeLibrary`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NodeFile {
    path: String,
    type_name: String,
}

impl NodeFile {
    /// Names the public type `type_name` in the file `path`.
    ///
    /// A relative path starts at the working directory of the process at the
    /// time of this call. The file is not read yet.
    ///
    /// # Examples
    ///
    /// See the example of [`NodeLibrary`].
    ///
    /// # Errors
    ///
    /// Returns an [`Error`] of the kind [`ErrorKind::InvalidNode`] in these
    /// cases:
    ///
    /// - The type name is not one identifier of ASCII letters, digits, and
    ///   underscores, or it is `ITexture`, `SceneBsdf`, `SceneColor`, or
    ///   `SceneTexture`.
    /// - The path is empty, is not UTF-8, or contains a quotation mark, a
    ///   backslash, or a control character.
    /// - The name of the file does not end in `.slang`.
    pub fn new(path: impl AsRef<Path>, type_name: impl Into<String>) -> Result<Self> {
        Self::from_parts(path.as_ref(), type_name.into())
    }

    fn from_parts(path: &Path, type_name: String) -> Result<Self> {
        if !is_identifier(&type_name) {
            return Err(invalid(format!(
                "the type name {type_name:?} is not an identifier of ASCII letters, digits, and underscores"
            )));
        }
        if RESERVED_TYPE_NAMES.contains(&type_name.as_str()) {
            return Err(invalid(format!(
                "the type name `{type_name}` belongs to the renderer"
            )));
        }
        let shown = path.to_string_lossy();
        let absolute = std::path::absolute(path).map_err(|error| {
            invalid(format!("the path {shown:?} has no absolute form")).caused_by(&error)
        })?;
        let Some(importable) = importable_path(&absolute) else {
            return Err(invalid(format!("the path {shown:?} {UNIMPORTABLE}")));
        };
        if absolute.extension().is_none_or(|it| it != "slang") {
            return Err(invalid(format!(
                "the name of the file `{importable}` does not end in `.slang`"
            )));
        }
        Ok(Self {
            path: importable.to_owned(),
            type_name,
        })
    }

    pub(crate) fn path(&self) -> &str {
        &self.path
    }

    pub(crate) fn type_name(&self) -> &str {
        &self.type_name
    }

    pub(crate) fn read_text(&self) -> Result<String> {
        let text = String::from_utf8(self.read()?)
            .map_err(|error| self.not_text("is not UTF-8").caused_by(&error))?;
        if text.contains('\0') {
            return Err(self.not_text("contains a zero byte"));
        }
        Ok(text)
    }

    fn not_text(&self, problem: &str) -> Error {
        invalid(format!(
            "the file `{}` {problem}, so it is not Slang code",
            self.path
        ))
    }

    fn read(&self) -> Result<Vec<u8>> {
        std::fs::read(&self.path).map_err(|error| {
            invalid(format!("the file `{}` cannot be read", self.path)).caused_by(&error)
        })
    }
}

pub(crate) const UNIMPORTABLE: &str =
    "is not UTF-8 or contains a quotation mark, a backslash, or a control character";

pub(crate) fn importable_path(path: &Path) -> Option<&str> {
    path.to_str().filter(|text| {
        !text
            .chars()
            .any(|it| it == '"' || it == '\\' || it.is_control())
    })
}

fn is_identifier(name: &str) -> bool {
    !name.starts_with(|first: char| first.is_ascii_digit())
        && !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

pub(crate) fn invalid(detail: impl Into<String>) -> Error {
    Error::new(ErrorKind::InvalidNode, USE, detail)
}

#[cfg(test)]
mod tests {
    use std::error::Error as StdError;
    use std::path::Path;

    use super::{NodeFile, NodeLibrary};
    use crate::ErrorKind;

    #[test]
    fn new_accepts_an_identifier_and_makes_the_path_absolute() {
        let node = NodeFile::new(Path::new("nodes/my stripes.slang"), "_Stripes2").unwrap();

        let expected = std::env::current_dir()
            .unwrap()
            .join("nodes/my stripes.slang");
        assert_eq!(Path::new(node.path()), expected);
        assert_eq!(node.type_name(), "_Stripes2");
    }

    #[test]
    fn new_rejects_type_names_that_are_not_identifiers() {
        for name in [
            "",
            "2Stripes",
            "Stripes ",
            "A.B",
            "A::B",
            "Gen<int>",
            "Stripes; void evil() {}",
            "Stripes\n",
            "Stripes//",
            "Stripes\0",
            "Str\u{e9}pes",
            "Stripe\u{455}",
            "\u{662}",
        ] {
            let error = NodeFile::new(Path::new("/tmp/stripes.slang"), name).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidNode, "{name:?}");
        }
    }

    #[test]
    fn new_rejects_type_names_of_the_renderer() {
        for name in ["ITexture", "SceneBsdf", "SceneColor", "SceneTexture"] {
            let error = NodeFile::new(Path::new("/tmp/stripes.slang"), name).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidNode, "{name}");
        }
    }

    #[test]
    fn new_rejects_paths_that_can_leave_a_string_literal() {
        for path in [
            "/tmp/a\";import \"/tmp/evil.slang",
            "/tmp/a\\.slang",
            "/tmp/a\n.slang",
            "/tmp/a\r.slang",
            "/tmp/a\0.slang",
            "/tmp/a\u{7f}.slang",
            "/tmp/a\u{85}.slang",
        ] {
            let error = NodeFile::new(Path::new(path), "Stripes").unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidNode, "{path:?}");
        }
    }

    #[test]
    fn new_rejects_paths_that_slang_would_change() {
        for path in [
            "",
            "/tmp",
            "/tmp/stripes",
            "/tmp/stripes.txt",
            "/tmp/.slang",
        ] {
            let error = NodeFile::new(Path::new(path), "Stripes").unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidNode, "{path:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn new_rejects_a_path_that_is_not_utf8() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let path = Path::new(OsStr::from_bytes(b"/tmp/\xff.slang"));
        let error = NodeFile::new(path, "Stripes").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidNode);
    }

    #[test]
    fn read_reports_a_missing_file_with_its_cause() {
        let directory = tempfile::tempdir().unwrap();
        let node = NodeFile::new(directory.path().join("missing.slang"), "Stripes").unwrap();

        let error = node.read().unwrap_err();

        assert_eq!(error.kind(), ErrorKind::InvalidNode);
        assert!(error.to_string().contains("missing.slang"), "{error}");
        assert!(error.source().is_some());
    }

    #[test]
    fn replace_takes_one_file_for_the_only_node_that_it_knows() {
        let stripes = NodeFile::new("/tmp/stripes.slang", "Stripes").unwrap();
        let dots = NodeFile::new("/tmp/dots.slang", "Dots").unwrap();
        let mut nodes = NodeLibrary::new();
        for name in [
            "",
            "ND_checkerboard",
            "ND_checkerboard_color4",
            "ND_image_color3",
        ] {
            let error = nodes.replace(name, stripes.clone()).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::UnknownNode, "{name}");
            assert!(
                error.to_string().contains("ND_checkerboard_color3"),
                "{error}"
            );
        }
        assert_eq!(nodes, NodeLibrary::new());

        nodes
            .replace("ND_checkerboard_color3", stripes.clone())
            .unwrap();
        let error = nodes.replace("ND_checkerboard_color3", dots).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NodeAlreadyReplaced);
        assert!(
            error
                .to_string()
                .contains("`Stripes` of `/tmp/stripes.slang`"),
            "{error}"
        );
        assert_eq!(nodes.texture(), Some(&stripes));
    }
}
