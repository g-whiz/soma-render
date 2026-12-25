use std::path::Path;

use crate::{Error, ErrorKind, Result};

const OPERATION: &str = "use a node file";

const RESERVED_TYPE_NAMES: [&str; 2] = ["ITexture", "SceneTexture"];

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct NodeFile {
    path: String,
    type_name: String,
}

impl NodeFile {
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "only tests have a kernel that takes a node file")
    )]
    pub(crate) fn new(path: &Path, type_name: &str) -> Result<Self> {
        if !is_identifier(type_name) {
            return Err(invalid(format!(
                "the type name {type_name:?} is not an identifier of ASCII letters, digits, and underscores"
            )));
        }
        if RESERVED_TYPE_NAMES.contains(&type_name) {
            return Err(invalid(format!(
                "the type name `{type_name}` belongs to the renderer"
            )));
        }
        let shown = path.to_string_lossy();
        let absolute = std::path::absolute(path).map_err(|error| {
            invalid(format!("the path {shown:?} has no absolute form")).caused_by(&error)
        })?;
        let Some(importable) = importable_path(&absolute) else {
            return Err(invalid(format!(
                "the path {shown:?} is not UTF-8 or contains a quotation mark, a backslash, or a control character"
            )));
        };
        if absolute.extension().is_none_or(|it| it != "slang") {
            return Err(invalid(format!(
                "the name of the file `{importable}` does not end in `.slang`"
            )));
        }
        Ok(Self {
            path: importable.to_owned(),
            type_name: type_name.to_owned(),
        })
    }

    pub(crate) fn path(&self) -> &str {
        &self.path
    }

    pub(crate) fn type_name(&self) -> &str {
        &self.type_name
    }

    pub(crate) fn read(&self) -> Result<Vec<u8>> {
        std::fs::read(&self.path).map_err(|error| {
            invalid(format!("the file `{}` cannot be read", self.path)).caused_by(&error)
        })
    }
}

/// Returns `path` as text that a string literal of Slang can hold unchanged.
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

fn invalid(detail: String) -> Error {
    Error::new(ErrorKind::InvalidNode, OPERATION, detail)
}

#[cfg(test)]
mod tests {
    use std::error::Error as StdError;
    use std::path::Path;

    use super::NodeFile;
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
        for name in ["ITexture", "SceneTexture"] {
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
        let node = NodeFile::new(&directory.path().join("missing.slang"), "Stripes").unwrap();

        let error = node.read().unwrap_err();

        assert_eq!(error.kind(), ErrorKind::InvalidNode);
        assert!(error.to_string().contains("missing.slang"), "{error}");
        assert!(error.source().is_some());
    }
}
