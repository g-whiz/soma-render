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

pub(crate) fn package(names: &[&str], content: &[u8]) -> Vec<u8> {
    const ALIGNMENT: usize = 64;
    const HEADER_BYTES: usize = 30;
    let short = |number: usize| u16::try_from(number).unwrap().to_le_bytes();
    let long = |number: usize| u32::try_from(number).unwrap().to_le_bytes();
    let checksum = crc32(content).to_le_bytes();
    let sizes = [long(content.len()), long(content.len())].concat();
    let padding = ALIGNMENT - HEADER_BYTES - names[0].len();
    let stored = [short(20), short(0), short(0), short(0), short(0)].concat();

    let mut bytes = b"PK\x03\x04".to_vec();
    bytes.extend_from_slice(&stored);
    bytes.extend_from_slice(&checksum);
    bytes.extend_from_slice(&sizes);
    bytes.extend_from_slice(&short(names[0].len()));
    bytes.extend_from_slice(&short(padding));
    bytes.extend_from_slice(names[0].as_bytes());
    bytes.extend_from_slice(&short(0x1986));
    bytes.extend_from_slice(&short(padding - 4));
    bytes.resize(ALIGNMENT, 0);
    bytes.extend_from_slice(content);

    let directory = bytes.len();
    for name in names {
        bytes.extend_from_slice(b"PK\x01\x02");
        bytes.extend_from_slice(&short(20));
        bytes.extend_from_slice(&stored);
        bytes.extend_from_slice(&checksum);
        bytes.extend_from_slice(&sizes);
        bytes.extend_from_slice(&short(name.len()));
        bytes.extend_from_slice(&[0; 16]);
        bytes.extend_from_slice(name.as_bytes());
    }
    let directory_bytes = bytes.len() - directory;
    bytes.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    bytes.extend_from_slice(&short(names.len()));
    bytes.extend_from_slice(&short(names.len()));
    bytes.extend_from_slice(&long(directory_bytes));
    bytes.extend_from_slice(&long(directory));
    bytes.extend_from_slice(&short(0));
    bytes
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(u32::MAX, |checksum, &byte| {
        (0..8).fold(checksum ^ u32::from(byte), |checksum, _| {
            (checksum >> 1) ^ (0xedb8_8320 & (checksum & 1).wrapping_neg())
        })
    })
}

pub(crate) fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}
