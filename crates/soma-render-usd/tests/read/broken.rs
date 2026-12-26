use std::error::Error as _;
use std::fs;

use soma_render_usd::{DiagnosticKind, Error, ErrorKind, ReadOptions, read_scene};

use crate::common::{Files, data};

fn read_bytes(name: &str, content: &[u8]) -> (Error, Files) {
    let files = Files::new();
    fs::write(files.path(name), content).unwrap();
    let error = read_scene(files.path(name), &ReadOptions::default()).unwrap_err();
    assert!(error.to_string().contains(name), "{error}");
    (error, files)
}

#[test]
fn syntax_error_in_a_text_root_file_has_a_position() {
    let content = b"#usda 1.0\ndef Mesh \"M\"\n{\n    point3f[] points = [(0, 0), (1, 0, 0)]\n}\n";
    let (error, files) = read_bytes("root.usda", content);
    assert_eq!(error.kind(), ErrorKind::Syntax);
    let [diagnostic] = error.diagnostics() else {
        panic!("{:?}", error.diagnostics());
    };
    assert_eq!(diagnostic.kind(), DiagnosticKind::MalformedLayer);
    assert_eq!(diagnostic.file(), Some(&*files.path("root.usda")));
    let position = diagnostic.position().unwrap();
    assert_eq!(position.line.get(), 4);
    assert_eq!(position.column.get(), 30);
    let message = diagnostic.message();
    assert!(!message.contains("root.usda"), "{message}");
    assert!(!message.contains("error:"), "{message}");
    assert!(error.source().is_some());
}

#[test]
fn malformed_text_files_are_syntax_errors() {
    let nested = format!(
        "#usda 1.0\n{}{}",
        "def \"a\" {".repeat(100_000),
        "}".repeat(100_000)
    );
    let cases: [&[u8]; 6] = [
        b"",
        b"this is not a USD file",
        b"#usda 1.0\ndef Mesh \"M\"\n{",
        b"#usda 1.0\ndef \"M\" (\n variants s\n) { }",
        b"#usda 1.0\ndef \"\xff\" { }",
        nested.as_bytes(),
    ];
    for content in cases {
        let (error, _files) = read_bytes("root.usda", content);
        assert_eq!(error.kind(), ErrorKind::Syntax, "{error}");
    }
}

#[test]
fn malformed_binary_files_are_syntax_errors() {
    let binary = fs::read(data("scenes/geometry.usdc")).unwrap();
    let mut far_contents = binary.clone();
    far_contents[16..24].copy_from_slice(&(1_u64 << 62).to_le_bytes());
    let garbage = [&binary[..8], &[0x5a; 2048]].concat();
    for content in [
        &binary[..binary.len() / 2],
        &binary[..88],
        &far_contents,
        &garbage,
    ] {
        let (error, _files) = read_bytes("root.usdc", content);
        assert_eq!(error.kind(), ErrorKind::Syntax, "{error}");
    }
}

#[test]
fn malformed_packages_are_syntax_errors() {
    let package = fs::read(data("scenes/geometry.usdz")).unwrap();
    for content in [&package[..package.len() / 2], b"not a package"] {
        let (error, _files) = read_bytes("root.usdz", content);
        assert_eq!(error.kind(), ErrorKind::Syntax, "{error}");
    }
}

#[test]
fn file_of_another_format_is_unsupported() {
    let (error, _files) = read_bytes("root.obj", b"v 0 0 0\n");
    assert_eq!(error.kind(), ErrorKind::UnsupportedFormat);
}

#[test]
fn root_that_cannot_be_read_is_an_io_error() {
    let files = Files::new();
    for path in [files.path("missing.usda"), files.path("")] {
        let error = read_scene(path, &ReadOptions::default()).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Io);
    }
}

#[test]
fn text_of_an_error_holds_no_control_characters() {
    let content = b"#usda 1.0\ndef \"M\" { \x1b[31m }\n";
    let (error, _files) = read_bytes("root.usda", content);
    let source = error.source().unwrap().to_string();
    for text in [
        error.to_string(),
        source,
        error.diagnostics()[0].to_string(),
    ] {
        assert!(!text.contains(char::is_control), "{text:?}");
    }
}
