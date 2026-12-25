use std::error::Error as _;
use std::fs;

use soma_render_usd::{DiagnosticKind, ErrorKind, ReadOptions};

use crate::common::{Files, TRIANGLE, data, findings, lenient};

fn referring_to(path: &str) -> String {
    format!("#usda 1.0\ndef \"R\" (references = @{path}@) {{ }}")
}

fn prop() -> String {
    format!("(\n defaultPrim = \"Prop\"\n)\ndef Mesh \"Prop\" {{ {TRIANGLE} }}")
}

fn check_refused(files: &Files) -> String {
    let outcome = files.read(&lenient()).unwrap();
    assert_eq!(
        findings(&outcome.diagnostics),
        [(DiagnosticKind::AssetRefused, "/R")],
        "{:?}",
        outcome.diagnostics
    );
    assert_eq!(outcome.scene.instances().len(), 0);
    outcome.diagnostics[0].message().to_owned()
}

fn in_subdirectory(reference: &str) -> (Files, ReadOptions) {
    let files = Files::new();
    files.write("prop.usda", &prop());
    fs::create_dir_all(files.path("scene/a")).unwrap();
    fs::write(files.path("scene/r.usda"), referring_to(reference)).unwrap();
    (files, lenient())
}

#[test]
fn file_above_the_root_directory_is_refused() {
    let outside = Files::new();
    outside.write("prop.usda", &prop());
    let absolute = outside.path("prop.usda");
    for reference in [
        "../prop.usda",
        "./a/../../prop.usda",
        absolute.to_str().unwrap(),
    ] {
        let (files, options) = in_subdirectory(reference);
        let outcome = soma_render_usd::read_scene(files.path("scene/r.usda"), &options).unwrap();
        assert_eq!(
            findings(&outcome.diagnostics),
            [(DiagnosticKind::AssetRefused, "/R")],
            "{reference}: {:?}",
            outcome.diagnostics
        );
        assert!(outcome.diagnostics[0].message().contains("asset_roots"));
        assert_eq!(outcome.scene.instances().len(), 0);
    }
}

#[test]
fn file_below_an_added_asset_root_is_read() {
    let (files, mut options) = in_subdirectory("../prop.usda");
    options.asset_roots.push(files.path(""));
    let outcome = soma_render_usd::read_scene(files.path("scene/r.usda"), &options).unwrap();
    assert!(outcome.diagnostics.is_empty(), "{:?}", outcome.diagnostics);
    assert_eq!(outcome.scene.instances().len(), 1);
}

#[test]
fn asset_root_that_is_no_directory_is_an_invalid_option() {
    let files = Files::with_root("");
    for name in ["missing", "root.usda"] {
        let mut options = ReadOptions::default();
        options.asset_roots.push(files.path(name));
        let error = files.read(&options).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidOptions);
        assert!(error.to_string().contains(name), "{error}");
        assert_eq!(error.source().is_some(), name == "missing", "{error}");
    }
}

#[test]
fn image_after_a_refused_one_is_missing() {
    let files = Files::with_root(
        "def DomeLight \"A\" { asset inputs:texture:file = @/dev/null@ }\ndef DomeLight \"B\" { asset inputs:texture:file = @./missing.png@ }",
    );
    let outcome = files.read(&lenient()).unwrap();
    assert_eq!(
        findings(&outcome.diagnostics),
        [
            (DiagnosticKind::AssetRefused, "/A"),
            (DiagnosticKind::MissingAsset, "/B"),
        ]
    );
}

#[test]
fn missing_layers_are_reported_with_the_layer_that_names_them() {
    let files = Files::with_root("");
    fs::write(files.root(), referring_to("./missing.usda")).unwrap();
    let outcome = files.read(&lenient()).unwrap();
    assert_eq!(
        findings(&outcome.diagnostics),
        [(DiagnosticKind::MissingAsset, "/R")]
    );
    assert_eq!(outcome.diagnostics[0].file(), Some(&*files.root()));

    fs::write(
        files.root(),
        "#usda 1.0\n(\n subLayers = [@./missing.usda@]\n)\n",
    )
    .unwrap();
    let outcome = files.read(&lenient()).unwrap();
    assert_eq!(
        findings(&outcome.diagnostics),
        [(DiagnosticKind::MissingAsset, "")]
    );
}

#[test]
fn sublayer_above_the_root_directory_is_refused() {
    let files = Files::with_root("");
    fs::write(
        files.root(),
        "#usda 1.0\n(\n subLayers = [@/dev/null@]\n)\n",
    )
    .unwrap();
    let outcome = files.read(&lenient()).unwrap();
    assert_eq!(
        findings(&outcome.diagnostics),
        [(DiagnosticKind::AssetRefused, "")]
    );
}

#[test]
fn malformed_layer_is_reported_with_its_file() {
    let files = Files::with_root("");
    fs::write(files.root(), referring_to("./bad.usda")).unwrap();
    files.write("bad.usda", "def {");
    let outcome = files.read(&lenient()).unwrap();
    assert_eq!(
        findings(&outcome.diagnostics),
        [(DiagnosticKind::MalformedLayer, "/R")]
    );
    assert_eq!(
        outcome.diagnostics[0].file(),
        Some(&*files.path("bad.usda"))
    );
}

#[test]
fn directory_is_refused_without_naming_the_asset_roots() {
    let files = Files::with_root("");
    fs::create_dir(files.path("folder.usda")).unwrap();
    fs::write(files.root(), referring_to("./folder.usda")).unwrap();
    assert!(!check_refused(&files).contains("asset_roots"));
}

#[test]
fn image_above_the_root_directory_is_refused() {
    let files = Files::with_root("def DomeLight \"R\" { asset inputs:texture:file = @/dev/null@ }");
    assert!(check_refused(&files).contains("asset_roots"));
}

#[cfg(unix)]
mod unix {
    use std::ffi::OsStr;
    use std::fs::{self, Permissions};
    use std::os::unix::ffi::OsStrExt as _;
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    use std::process::Command;

    use soma_render_usd::{DiagnosticKind, ErrorKind, ReadOptions, read_scene};

    use super::{check_refused, data, prop, referring_to};
    use crate::common::{Files, findings, lenient, package};

    #[test]
    fn symbolic_link_out_of_the_root_directory_is_refused() {
        let outside = Files::new();
        outside.write("prop.usda", &prop());
        fs::create_dir(outside.path("directory")).unwrap();
        outside.write("directory/prop.usda", &prop());
        let files = Files::with_root("");
        symlink(outside.path("prop.usda"), files.path("link.usda")).unwrap();
        symlink(outside.path("directory"), files.path("linked")).unwrap();
        for reference in ["./link.usda", "./linked/prop.usda"] {
            fs::write(files.root(), referring_to(reference)).unwrap();
            assert!(check_refused(&files).contains("asset_roots"));
        }
    }

    #[test]
    fn symbolic_link_inside_the_root_directory_is_followed() {
        let files = Files::with_root("");
        files.write("prop.usda", &prop());
        symlink(files.path("prop.usda"), files.path("link.usda")).unwrap();
        fs::write(files.root(), referring_to("./link.usda")).unwrap();
        let outcome = files.read(&lenient()).unwrap();
        assert_eq!(outcome.scene.instances().len(), 1);
    }

    #[test]
    fn package_behind_a_symbolic_link_is_refused() {
        let files = Files::with_root("");
        symlink(data("scenes/geometry.usdz"), files.path("p.usdz")).unwrap();
        for reference in ["./p.usdz", "./p.usdz[geometry.usda]"] {
            fs::write(files.root(), referring_to(reference)).unwrap();
            assert!(check_refused(&files).contains("asset_roots"));
        }
    }

    #[test]
    fn named_pipe_is_refused_without_blocking() {
        let files = Files::with_root("");
        let status = Command::new("mkfifo")
            .arg(files.path("pipe.usda"))
            .status()
            .unwrap();
        assert!(status.success());
        fs::write(files.root(), referring_to("./pipe.usda")).unwrap();
        assert!(!check_refused(&files).contains("asset_roots"));
        let error = read_scene(files.path("pipe.usda"), &ReadOptions::default()).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Io);
    }

    #[test]
    fn layer_without_read_permission_is_a_missing_asset() {
        let files = Files::with_root(
            "def \"R\" (references = @./locked.usda@</P>) { }\ndef \"Q\" (references = @./link.usda@</P>) { }",
        );
        files.write("locked.usda", "def \"P\" { }");
        symlink(files.path("locked.usda"), files.path("link.usda")).unwrap();
        fs::set_permissions(files.path("locked.usda"), Permissions::from_mode(0o000)).unwrap();
        if fs::File::open(files.path("locked.usda")).is_ok() {
            return;
        }
        let outcome = files.read(&lenient()).unwrap();
        assert_eq!(
            findings(&outcome.diagnostics),
            [
                (DiagnosticKind::MissingAsset, "/R"),
                (DiagnosticKind::MissingAsset, "/Q"),
            ]
        );
        for diagnostic in &outcome.diagnostics {
            assert!(diagnostic.message().contains("cannot be read"));
        }
    }

    #[test]
    fn package_without_read_permission_is_a_missing_asset() {
        let files = Files::with_root(
            "def \"P\" (references = @./p.usdz@</P>) { }\ndef \"Q\" (references = @./p.usdz[a.usda]@</P>) { }\ndef DomeLight \"L\" { asset inputs:texture:file = @./p.usdz[a.png]@ }",
        );
        let layer = b"#usda 1.0\ndef \"P\" { }\n";
        fs::write(files.path("p.usdz"), package(&["a.usda", "a.png"], layer)).unwrap();
        let outcome = files.read(&ReadOptions::default()).unwrap();
        assert_eq!(findings(&outcome.diagnostics), []);
        fs::set_permissions(files.path("p.usdz"), Permissions::from_mode(0o000)).unwrap();
        if fs::File::open(files.path("p.usdz")).is_ok() {
            return;
        }
        let outcome = files.read(&lenient()).unwrap();
        let mut found = findings(&outcome.diagnostics);
        found.sort_by_key(|&(_, prim)| prim);
        assert_eq!(
            found,
            ["/L", "/P", "/Q"].map(|prim| (DiagnosticKind::MissingAsset, prim))
        );
        for diagnostic in &outcome.diagnostics {
            let message = diagnostic.message();
            assert!(
                message.contains("cannot be read: Permission denied"),
                "{message}"
            );
        }
        let error = read_scene(files.path("p.usdz"), &ReadOptions::default()).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Io, "{error}");
    }

    #[test]
    fn root_path_that_is_not_utf8_is_invalid() {
        let path = OsStr::from_bytes(b"/tmp/\xff.usda");
        let error = read_scene(path, &ReadOptions::default()).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidPath);
    }
}
