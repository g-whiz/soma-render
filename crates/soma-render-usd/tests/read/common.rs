use std::fs;
use std::path::{Path, PathBuf};

use soma_render_usd::{
    Diagnostic, DiagnosticKind, Error, ReadOptions, ReadOutcome, Strictness, read_scene,
};
use tempfile::TempDir;

pub(crate) const TRIANGLE: &str = r#"
    uniform token subdivisionScheme = "none"
    point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
"#;

pub(crate) struct Files {
    directory: TempDir,
}

impl Files {
    pub(crate) fn new() -> Self {
        Self {
            directory: tempfile::tempdir().unwrap(),
        }
    }

    pub(crate) fn with_root(content: &str) -> Self {
        let files = Self::new();
        files.write("root.usda", content);
        files
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.directory.path().canonicalize().unwrap().join(name)
    }

    pub(crate) fn root(&self) -> PathBuf {
        self.path("root.usda")
    }

    pub(crate) fn write(&self, name: &str, content: &str) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("#usda 1.0\n{content}")).unwrap();
    }

    pub(crate) fn read(&self, options: &ReadOptions) -> Result<ReadOutcome, Error> {
        read_scene(self.root(), options)
    }
}

pub(crate) fn lenient() -> ReadOptions {
    let mut options = ReadOptions::default();
    options.strictness = Strictness::Lenient;
    options
}

pub(crate) fn read_lenient(content: &str) -> ReadOutcome {
    Files::with_root(content).read(&lenient()).unwrap()
}

pub(crate) fn findings(diagnostics: &[Diagnostic]) -> Vec<(DiagnosticKind, &str)> {
    diagnostics
        .iter()
        .map(|diagnostic| (diagnostic.kind(), diagnostic.prim().unwrap_or_default()))
        .collect()
}

pub(crate) fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}
