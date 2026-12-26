use std::error::Error as _;
use std::fs;

use soma_render::scene::LightShape;
use soma_render_usd::{DiagnosticKind, ErrorKind, ReadOptions, read_scene};

use crate::common::{Files, TRIANGLE, data, findings, lenient, package};

fn referring_to(path: &str) -> String {
    format!("#usda 1.0\ndef \"R\" (references = @{path}@) {{ }}")
}

fn prop() -> String {
    format!("(\n defaultPrim = \"Prop\"\n)\ndef Mesh \"Prop\" {{ {TRIANGLE} }}")
}

fn with_sublayer(path: &str) -> String {
    format!("#usda 1.0\n(\n subLayers = [@{path}@]\n)\n")
}

fn check_refused(files: &Files) -> String {
    check_refused_at(files, "/R")
}

fn check_refused_at(files: &Files, prim: &str) -> String {
    let outcome = files.read(&lenient()).unwrap();
    assert_eq!(
        findings(&outcome.diagnostics),
        [(DiagnosticKind::AssetRefused, prim)],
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
        let outcome = read_scene(files.path("scene/r.usda"), &options).unwrap();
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
    let outcome = read_scene(files.path("scene/r.usda"), &options).unwrap();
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

#[test]
fn package_entry_with_square_brackets_in_its_name_is_read() {
    let content = b"image";
    let files = Files::with_root(
        "def DomeLight \"L\" { asset inputs:texture:file = @./p.usdz[tex[1].png]@ }",
    );
    fs::write(files.path("p.usdz"), package(&["tex[1].png"], content)).unwrap();
    let outcome = files.read(&ReadOptions::default()).unwrap();
    assert_eq!(findings(&outcome.diagnostics), []);
    let (_, light) = outcome.scene.lights().next().unwrap();
    let LightShape::Dome {
        image: Some(image), ..
    } = &light.shape
    else {
        panic!("{light:?}");
    };
    assert_eq!(&*image.bytes, content);
}

#[test]
fn malformed_sublayer_inside_a_package_is_not_called_missing() {
    let layer = b"#usda 1.0\n(\n subLayers = [@./b.usdc@]\n)\ndef \"P\" { }\n";
    let files = Files::with_root("def \"R\" (references = @./p.usdz[a.usda]@</P>) { }");
    fs::write(files.path("p.usdz"), package(&["a.usda", "b.usdc"], layer)).unwrap();
    let outcome = files.read(&lenient()).unwrap();
    assert_eq!(
        findings(&outcome.diagnostics),
        [(DiagnosticKind::MalformedLayer, "")]
    );
}

#[test]
fn sublayer_that_leaves_its_package_is_missing_even_when_the_file_exists() {
    let layer = b"#usda 1.0\n(\n subLayers = [@../look.usda@]\n)\ndef \"P\" { }\n";
    let (files, options) = in_subdirectory("./p.usdz");
    files.write("look.usda", "");
    fs::write(files.path("scene/p.usdz"), package(&["a.usda"], layer)).unwrap();
    for reference in ["./p.usdz", "./p.usdz[a.usda]"] {
        let content = format!("#usda 1.0\ndef \"R\" (references = @{reference}@</P>) {{ }}");
        fs::write(files.path("scene/r.usda"), content).unwrap();
        let outcome = read_scene(files.path("scene/r.usda"), &options).unwrap();
        assert_eq!(
            findings(&outcome.diagnostics),
            [(DiagnosticKind::MissingAsset, "")]
        );
        let message = outcome.diagnostics[0].message();
        assert!(message.contains("does not exist"), "{message}");
    }
}

#[test]
fn file_beside_a_package_does_not_hide_a_malformed_sublayer_inside_it() {
    for path in ["./b.usdc", "b.usdc"] {
        let layer = format!("#usda 1.0\n(\n subLayers = [@{path}@]\n)\ndef \"P\" {{ }}\n");
        let files = Files::with_root("def \"R\" (references = @./p.usdz[a.usda]@</P>) { }");
        let bytes = package(&["a.usda", "b.usdc"], layer.as_bytes());
        fs::write(files.path("p.usdz"), bytes).unwrap();
        fs::create_dir(files.path("b.usdc")).unwrap();
        let outcome = files.read(&lenient()).unwrap();
        assert_eq!(
            findings(&outcome.diagnostics),
            [(DiagnosticKind::MalformedLayer, "")]
        );
    }
}

#[cfg(unix)]
mod unix {
    use std::ffi::OsStr;
    use std::fs::{self, Permissions};
    use std::os::unix::ffi::OsStrExt as _;
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    use std::path::Path;
    use std::process::Command;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use soma_render_usd::{DiagnosticKind, ErrorKind, ReadOptions, read_scene};

    use super::{check_refused, check_refused_at, data, prop, referring_to, with_sublayer};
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
        for reference in [
            "./p.usdz",
            "./p.usdz[geometry.usda]",
            "p.usdz[geometry.usda]",
        ] {
            fs::write(files.root(), referring_to(reference)).unwrap();
            assert!(check_refused(&files).contains("asset_roots"));
            fs::write(files.root(), with_sublayer(reference)).unwrap();
            assert!(check_refused_at(&files, "").contains("asset_roots"));
        }
    }

    fn named_pipe(path: &Path) {
        let status = Command::new("mkfifo").arg(path).status().unwrap();
        assert!(status.success());
    }

    fn check_refused_without_opening(files: Files, prim: &'static str) -> String {
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || sender.send(check_refused_at(&files, prim)));
        let message = receiver.recv_timeout(Duration::from_secs(120));
        message.expect("the reader opens the named pipe or reports something else")
    }

    #[test]
    fn refused_packages_are_never_opened() {
        let outside = Files::new();
        named_pipe(&outside.path("p.usdz"));
        let absolute = outside.path("p.usdz").to_str().unwrap().to_owned();
        for entry in ["a.usda", "./a.usda", "x.usdz[./a.usda]"] {
            for (path, is_outside) in [
                (absolute.as_str(), true),
                ("./sub/../linked/p.usdz", true),
                ("./pipe.usdz", false),
                ("pipe.usdz", false),
            ] {
                let reference = format!("{path}[{entry}]");
                for (content, prim) in [
                    (referring_to(&reference), "/R"),
                    (with_sublayer(&reference), ""),
                ] {
                    let files = Files::new();
                    fs::create_dir(files.path("sub")).unwrap();
                    symlink(outside.path(""), files.path("linked")).unwrap();
                    named_pipe(&files.path("pipe.usdz"));
                    fs::write(files.root(), content).unwrap();
                    let message = check_refused_without_opening(files, prim);
                    assert_eq!(message.contains("asset_roots"), is_outside, "{message}");
                }
            }
        }
    }

    #[test]
    fn error_of_the_operating_system_reaches_the_diagnostic() {
        let scene = |layer: &str, package: &str, image: &str| {
            format!(
                "def \"R\" (references = @{layer}@</P>) {{ }}\ndef \"Q\" (references = @{package}[a.usda]@</P>) {{ }}\ndef DomeLight \"L\" {{ asset inputs:texture:file = @{image}@ }}"
            )
        };
        let check = |files: &Files| {
            let outcome = files.read(&lenient()).unwrap();
            let mut found = findings(&outcome.diagnostics);
            found.sort_by_key(|&(_, prim)| prim);
            assert_eq!(
                found,
                ["/L", "/Q", "/R"].map(|prim| (DiagnosticKind::MissingAsset, prim)),
                "{:?}",
                outcome.diagnostics
            );
            for diagnostic in &outcome.diagnostics {
                let message = diagnostic.message();
                assert!(
                    message.contains("cannot be read: ") && message.contains("(os error "),
                    "{message}"
                );
            }
        };
        let files = Files::new();
        for name in ["l.usda", "l.usdz", "l.png"] {
            symlink(files.path(name), files.path(name)).unwrap();
        }
        for prefix in ["./", ""] {
            let [layer, package, image] =
                ["l.usda", "l.usdz", "l.png"].map(|name| format!("{prefix}{name}"));
            files.write("root.usda", &scene(&layer, &package, &image));
            check(&files);
        }

        files.write("closed/a.usda", "");
        fs::set_permissions(files.path("closed"), Permissions::from_mode(0o000)).unwrap();
        let is_closed = fs::metadata(files.path("closed/a.usda")).is_err();
        if !is_closed {
            println!("the user can read every file, so the closed directory is not checked");
        }
        for prefix in ["./", ""].into_iter().filter(|_| is_closed) {
            let [layer, package, image] =
                ["a.usda", "p.usdz", "i.png"].map(|name| format!("{prefix}closed/{name}"));
            files.write("root.usda", &scene(&layer, &package, &image));
            check(&files);
        }
        fs::set_permissions(files.path("closed"), Permissions::from_mode(0o700)).unwrap();
    }

    #[test]
    fn image_without_read_permission_is_a_missing_asset() {
        let files =
            Files::with_root("def DomeLight \"L\" { asset inputs:texture:file = @./i.png@ }");
        fs::write(files.path("i.png"), "image").unwrap();
        fs::set_permissions(files.path("i.png"), Permissions::from_mode(0o000)).unwrap();
        if fs::File::open(files.path("i.png")).is_ok() {
            println!("the user can read every file, so this test checks nothing");
            return;
        }
        let outcome = files.read(&lenient()).unwrap();
        assert_eq!(
            findings(&outcome.diagnostics),
            [(DiagnosticKind::MissingAsset, "/L")]
        );
        let message = outcome.diagnostics[0].message();
        assert!(message.contains("Permission denied"), "{message}");
    }

    #[test]
    fn named_pipe_is_refused_without_blocking() {
        let files = Files::with_root("");
        named_pipe(&files.path("pipe.usda"));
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
            println!("the user can read every file, so this test checks nothing");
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
            println!("the user can read every file, so this test checks nothing");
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
