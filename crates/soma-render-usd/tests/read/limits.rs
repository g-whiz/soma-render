use std::fmt::Write as _;
use std::fs;

use soma_render_usd::{DiagnosticKind, ErrorKind, Limits, ReadOptions};

use crate::common::{Files, TRIANGLE, findings, lenient, package};

fn check_limit(files: &Files, name: &str, exact: impl Fn(&mut Limits, bool)) {
    let mut options = lenient();
    exact(&mut options.limits, true);
    let outcome = files.read(&options).unwrap();
    assert!(outcome.diagnostics.is_empty(), "{:?}", outcome.diagnostics);
    exact(&mut options.limits, false);
    let error = files.read(&options).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    assert!(error.to_string().contains(name), "{error}");
}

fn triangle_with(more: &str) -> String {
    format!("def Mesh \"M\" {{ {TRIANGLE} {more} }}")
}

fn size(files: &Files, name: &str) -> u64 {
    fs::metadata(files.path(name)).unwrap().len()
}

#[test]
fn max_file_bytes_applies_to_the_root_and_to_other_files() {
    let files = Files::with_root(&triangle_with(""));
    let root = size(&files, "root.usda");
    check_limit(&files, "max_file_bytes", |limits, fits| {
        limits.max_file_bytes = if fits { root } else { root - 1 };
    });

    files.write(
        "big.usda",
        &format!("def \"P\" {{ }}\n{}", " ".repeat(5000)),
    );
    files.write("root.usda", "def \"R\" (references = @./big.usda@</P>) { }");
    let big = size(&files, "big.usda");
    check_limit(&files, "max_file_bytes", |limits, fits| {
        limits.max_file_bytes = if fits { big } else { big - 1 };
    });
}

#[test]
fn max_total_file_bytes_counts_each_file_once() {
    let files = Files::with_root(
        "def \"A\" (references = @./p.usda@</P>) { }\ndef \"B\" (references = @./p.usda@</P>) { }",
    );
    files.write("p.usda", "def \"P\" { }");
    let total = size(&files, "root.usda") + size(&files, "p.usda");
    check_limit(&files, "max_total_file_bytes", |limits, fits| {
        limits.max_total_file_bytes = if fits { total } else { total - 1 };
    });
}

#[test]
fn max_scene_bytes_counts_arrays_and_images() {
    let uvs = "texCoord2f[] primvars:st = [(0, 0)] (interpolation = \"constant\")";
    let files = Files::with_root(&triangle_with(uvs));
    let bytes = 3 * 12 + 16 + 3 * 8;
    check_limit(&files, "max_scene_bytes", |limits, fits| {
        limits.max_scene_bytes = if fits { bytes } else { bytes - 1 };
    });

    let normals =
        "normal3f[] normals = [(0, 0, 1), (0, 0, 1), (0, 0, 1)] (interpolation = \"faceVarying\")";
    let subset = "def GeomSubset \"S\" { uniform token familyName = \"materialBind\"\n int[] indices = [0] }";
    let files = Files::with_root(&triangle_with(&format!("{normals}\n{subset}")));
    let bytes = 3 * 12 + 16 + 3 * 12 + 4;
    check_limit(&files, "max_scene_bytes", |limits, fits| {
        limits.max_scene_bytes = if fits { bytes } else { bytes - 1 };
    });

    let files = Files::with_root(
        "def DomeLight \"A\" { asset inputs:texture:file = @./i.png@ }\ndef DomeLight \"B\" { asset inputs:texture:file = @./i.png@ }",
    );
    fs::write(files.path("i.png"), [0; 100]).unwrap();
    let name = files.path("i.png").canonicalize().unwrap();
    let bytes = 100 + 2 * u64::try_from(name.as_os_str().len()).unwrap();
    check_limit(&files, "max_scene_bytes", |limits, fits| {
        limits.max_scene_bytes = if fits { bytes } else { bytes - 1 };
    });
}

#[test]
fn max_prims_counts_the_prims_that_the_walk_visits() {
    let files = Files::with_root(
        "def \"A\" (instanceable = true\n references = </_c>) { }\ndef \"B\" (instanceable = true\n references = </_c>) { }\nclass \"_c\" { def \"X\" { } }",
    );
    check_limit(&files, "max_prims", |limits, fits| {
        limits.max_prims = if fits { 4 } else { 3 };
    });
}

fn nested_instancers(depth: usize, copies: usize) -> String {
    let mut content = String::new();
    for level in 0..depth {
        let prototype = if level + 1 == depth {
            "/T".to_owned()
        } else {
            format!("/_P{}", level + 1)
        };
        let indices = vec!["0"; copies].join(", ");
        let positions = vec!["(0, 0, 0)"; copies].join(", ");
        let (specifier, name) = if level == 0 {
            ("def", "P".to_owned())
        } else {
            ("class", format!("_P{level}"))
        };
        write!(
            content,
            "{specifier} PointInstancer \"{name}\" {{ rel prototypes = <{prototype}>\n int[] protoIndices = [{indices}]\n point3f[] positions = [{positions}] }}\n"
        )
        .unwrap();
    }
    content + &format!("class Mesh \"T\" {{ {TRIANGLE} }}")
}

#[test]
fn max_instances_counts_the_product_of_nested_instancers() {
    let files = Files::with_root(&nested_instancers(2, 10));
    check_limit(&files, "max_instances", |limits, fits| {
        limits.max_instances = if fits { 100 } else { 99 };
    });
}

#[test]
fn nested_instancers_cannot_multiply_without_bound() {
    let files = Files::with_root(&nested_instancers(200, 1000));
    let error = files.read(&lenient()).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
}

#[test]
fn max_depth_applies_to_prims_and_to_instancers() {
    let files = Files::with_root(&format!("{}{}", "def \"a\" { ".repeat(9), "}".repeat(9)));
    check_limit(&files, "max_depth", |limits, fits| {
        limits.max_depth = if fits { 9 } else { 8 };
    });
    let files = Files::with_root(&nested_instancers(5, 1));
    check_limit(&files, "max_depth", |limits, fits| {
        limits.max_depth = if fits { 5 } else { 4 };
    });
}

#[test]
fn default_max_depth_allows_that_many_nested_instancers() {
    let limit = usize::try_from(Limits::default().max_depth).unwrap();
    let outcome = Files::with_root(&nested_instancers(limit, 1))
        .read(&ReadOptions::default())
        .unwrap();
    assert_eq!(outcome.scene.instances().len(), 1);
    let error = Files::with_root(&nested_instancers(limit + 1, 1))
        .read(&ReadOptions::default())
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
}

fn chained_references(levels: usize) -> Files {
    let mut content = "class \"_0\" { }\n".to_owned();
    for level in 1..=levels {
        let next = level - 1;
        writeln!(
            content,
            "class \"_{level}\" {{ def \"a\" {{ def \"b\" {{ def \"c\" {{ def \"d\" (references = </_{next}>) {{ }} }} }} }} }}"
        )
        .unwrap();
    }
    Files::with_root(&format!(
        "{content} def \"R\" (references = </_{levels}>) {{ }}"
    ))
}

#[test]
fn deep_composition_through_references_exceeds_max_depth() {
    let error = chained_references(80)
        .read(&ReadOptions::default())
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded, "{error}");
    assert!(error.to_string().contains("max_depth"), "{error}");
}

#[test]
fn too_many_levels_of_references_are_a_composition_problem() {
    let mut options = lenient();
    options.limits.max_depth = 1000;
    let outcome = chained_references(150).read(&options).unwrap();
    assert_eq!(outcome.diagnostics.len(), 1);
    assert_eq!(outcome.diagnostics[0].kind(), DiagnosticKind::Composition);
}

#[test]
fn doubling_references_exceed_max_prims() {
    let mut content = "class \"_0\" { }\n".to_owned();
    for level in 1..=40 {
        let next = level - 1;
        writeln!(
            content,
            "class \"_{level}\" {{ def \"a\" (references = </_{next}>) {{ }}\n def \"b\" (references = </_{next}>) {{ }} }}"
        )
        .unwrap();
    }
    content += "def \"R\" (references = </_40>) { }";
    let mut options = ReadOptions::default();
    options.limits.max_prims = 1000;
    let error = Files::with_root(&content).read(&options).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    assert!(error.to_string().contains("max_prims"), "{error}");
}

#[test]
fn max_depth_applies_to_connections_between_interfaces() {
    let mut content = format!(
        "def Mesh \"M\" {{ {TRIANGLE} rel material:binding = </Mat> }}\ndef Material \"Mat\" {{ token outputs:surface.connect = </Mat/S.outputs:out>\n def Shader \"S\" {{ uniform token info:id = \"X\"\n token outputs:out\n float inputs:x.connect = </Mat.inputs:i0> }}\n"
    );
    for link in 0..20 {
        let next = link + 1;
        writeln!(
            content,
            "float inputs:i{link}.connect = </Mat.inputs:i{next}>"
        )
        .unwrap();
    }
    content += "float inputs:i20 = 1 }";
    let files = Files::with_root(&content);
    check_limit(&files, "max_depth", |limits, fits| {
        limits.max_depth = if fits { 21 } else { 20 };
    });
}

fn text_material(shader_count: usize, text: &str) -> Files {
    let mut content = format!(
        "def Mesh \"M\" {{ {TRIANGLE} rel material:binding = </Mat> }}\ndef Material \"Mat\" {{ token outputs:surface.connect = </Mat/S0.outputs:out>\n string inputs:t = \"{text}\"\n"
    );
    for shader in 0..shader_count {
        let next = if shader + 1 < shader_count {
            format!(
                "token inputs:next.connect = </Mat/S{}.outputs:out>",
                shader + 1
            )
        } else {
            "token inputs:last = \"end\"".to_owned()
        };
        writeln!(
            content,
            "def Shader \"S{shader}\" {{ uniform token info:id = \"id\"\n token outputs:out\n string inputs:t.connect = </Mat.inputs:t>\n {next} }}"
        )
        .unwrap();
    }
    Files::with_root(&(content + "}"))
}

#[test]
fn max_scene_bytes_counts_the_texts_of_materials() {
    let mesh = 3 * 12 + 16;
    let last = ["id", "t", "last", "end"].concat();
    let one = ["/Mat", "/Mat/S0", "out", &last].concat();
    let two = [
        "/Mat", "/Mat/S0", "out", "id", "t", "next", "out", "/Mat/S1", &last,
    ]
    .concat();
    for (shaders, names) in [(1, one), (2, two)] {
        let bytes = mesh + u64::try_from(names.len() + shaders * 100).unwrap();
        check_limit(
            &text_material(shaders, &"x".repeat(100)),
            "max_scene_bytes",
            |limits, fits| {
                limits.max_scene_bytes = if fits { bytes } else { bytes - 1 };
            },
        );
    }
}

#[test]
fn text_that_many_shaders_share_cannot_multiply_without_bound() {
    let files = text_material(200, &"x".repeat(100_000));
    let mut options = lenient();
    options.limits.max_scene_bytes = 10_000_000;
    let error = files.read(&options).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    assert!(error.to_string().contains("max_scene_bytes"), "{error}");
}

#[test]
fn long_text_in_a_diagnostic_is_cut() {
    let mut content = format!(
        "class Mesh \"_c\" {{ {TRIANGLE} uniform token orientation = \"{}\" }}\n",
        "x".repeat(1_000_000)
    );
    for prim in 0..20 {
        writeln!(content, "def \"P{prim}\" (references = </_c>) {{ }}").unwrap();
    }
    writeln!(content, "def Cube \"{}\" {{ }}", "y".repeat(1_000_000)).unwrap();
    let outcome = Files::with_root(&content).read(&lenient()).unwrap();
    assert_eq!(outcome.diagnostics.len(), 21);
    for diagnostic in &outcome.diagnostics {
        assert!(diagnostic.message().len() <= 4096);
        assert!(diagnostic.prim().unwrap().len() <= 4096);
        assert!(diagnostic.to_string().len() <= 10_000);
    }
    let message = outcome.diagnostics[0].message();
    assert!(message.contains("is not a valid orientation"), "{message}");
}

#[test]
fn long_attribute_name_does_not_hide_the_end_of_a_message() {
    let name = "x".repeat(5000);
    for (input, end) in [
        (
            format!("float inputs:{name}.timeSamples = {{ 1: 1 }}"),
            "the option time can select another time",
        ),
        (
            format!("color3f inputs:{name} = (1, 0, 0) (colorSpace = \"lin_ap1_scene\")"),
            "only linear Rec. 709 is supported",
        ),
    ] {
        let content = format!(
            "def Mesh \"M\" (prepend apiSchemas = [\"MaterialBindingAPI\"]) {{ {TRIANGLE} rel material:binding = </T> }}\ndef Material \"T\" {{ token outputs:mtlx:surface.connect = </T/S.outputs:out>\n def Shader \"S\" {{ uniform token info:id = \"ND_surface\"\n {input}\n token outputs:out }} }}"
        );
        let outcome = Files::with_root(&content).read(&lenient()).unwrap();
        assert_eq!(outcome.diagnostics.len(), 1);
        let message = outcome.diagnostics[0].message();
        assert!(message.ends_with(end), "{message}");
        assert!(message.len() < 3000, "{message}");
    }
}

#[test]
fn max_instances_counts_the_copies_of_an_empty_prototype() {
    let nested = nested_instancers(2, 10).replace("class Mesh", "class Scope");
    let files = Files::with_root(&nested);
    check_limit(&files, "max_instances", |limits, fits| {
        limits.max_instances = if fits { 10 } else { 9 };
    });
}

#[test]
fn too_many_copies_exceed_the_limit_before_their_transforms_are_read() {
    let content = nested_instancers(1, 100).replace(
        "point3f[] positions = [(0, 0, 0), ",
        "point3f[] positions = [",
    );
    let files = Files::with_root(&content);
    let mut options = lenient();
    let outcome = files.read(&options).unwrap();
    assert_eq!(
        findings(&outcome.diagnostics),
        [(DiagnosticKind::InvalidData, "/P")]
    );
    options.limits.max_instances = 99;
    let error = files.read(&options).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
}

#[test]
fn copies_that_are_masked_do_not_count() {
    let mask = "int64[] invisibleIds = [0, 1, 2]\n int[] protoIndices";
    let files = Files::with_root(&nested_instancers(1, 10).replacen("int[] protoIndices", mask, 1));
    check_limit(&files, "max_instances", |limits, fits| {
        limits.max_instances = if fits { 7 } else { 6 };
    });
}

fn references(paths: &[&str]) -> String {
    let mut content = String::new();
    for (number, path) in paths.iter().enumerate() {
        writeln!(
            content,
            "def \"R{number}\" (references = @{path}@</P>) {{ }}"
        )
        .unwrap();
    }
    content
}

#[test]
fn max_total_file_bytes_counts_each_name_of_a_shared_package_entry() {
    let layer = format!("#usda 1.0\ndef \"P\" {{ }}\n{}", " ".repeat(1000));
    let names = ["a.usda", "b.usda", "c.usda"];
    let files = Files::with_root(&references(&[
        "./p.usdz[a.usda]",
        "./p.usdz[b.usda]",
        "./p.usdz[c.usda]",
    ]));
    fs::write(files.path("p.usdz"), package(&names, layer.as_bytes())).unwrap();
    let entries = 3 * u64::try_from(layer.len()).unwrap();
    let total = size(&files, "root.usda") + size(&files, "p.usdz") + entries;
    check_limit(&files, "max_total_file_bytes", |limits, fits| {
        limits.max_total_file_bytes = if fits { total } else { total - 1 };
    });
}

#[test]
fn max_total_file_bytes_counts_packages_inside_a_package() {
    let layer = b"#usda 1.0\ndef \"P\" { }\n";
    let inner = package(&["a.usda"], layer);
    let files = Files::with_root(&references(&[
        "./p.usdz[x.usdz[a.usda]]",
        "./p.usdz[y.usdz[a.usda]]",
    ]));
    fs::write(files.path("p.usdz"), package(&["x.usdz", "y.usdz"], &inner)).unwrap();
    let entries = 2 * u64::try_from(inner.len() + layer.len()).unwrap();
    let total = size(&files, "root.usda") + size(&files, "p.usdz") + entries;
    check_limit(&files, "max_total_file_bytes", |limits, fits| {
        limits.max_total_file_bytes = if fits { total } else { total - 1 };
    });
}

fn nested_path(outermost: &str, nested_count: usize) -> String {
    let nested = "[x.usdz".repeat(nested_count);
    format!("{outermost}{nested}[a.usda]{}", "]".repeat(nested_count))
}

#[test]
fn path_with_more_than_32_nested_packages_is_refused() {
    let layer = b"#usda 1.0\ndef \"P\" { }\n";
    for (nested_count, kind, message) in [
        (32, DiagnosticKind::MissingAsset, "does not exist"),
        (
            33,
            DiagnosticKind::AssetRefused,
            "more than 32 packages nested",
        ),
    ] {
        let path = nested_path("./p.usdz", nested_count);
        let sublayer = format!("(\n subLayers = [@{path}@]\n)");
        for (content, prim) in [(references(&[&path]), "/R0"), (sublayer, "")] {
            let files = Files::with_root(&content);
            fs::write(files.path("p.usdz"), package(&["a.usda"], layer)).unwrap();
            let outcome = files.read(&lenient()).unwrap();
            assert_eq!(findings(&outcome.diagnostics), [(kind, prim)]);
            let found = outcome.diagnostics[0].message();
            assert!(found.contains(message), "{found}");
        }
    }
}

#[test]
fn layer_inside_three_nested_packages_is_read() {
    let mut content = b"#usda 1.0\ndef \"P\" { }\n".to_vec();
    content = package(&["a.usda"], &content);
    for _ in 0..3 {
        content = package(&["x.usdz"], &content);
    }
    let files = Files::with_root(&references(&[&nested_path("./p.usdz", 3)]));
    fs::write(files.path("p.usdz"), content).unwrap();
    let outcome = files.read(&lenient()).unwrap();
    assert_eq!(findings(&outcome.diagnostics), []);
}

#[test]
fn packages_that_are_not_archives_are_malformed_layers() {
    let files = Files::with_root(&references(&[
        "./p.usdz[a.usda]",
        "./q.usdz[x.usdz[a.usda]]",
    ]));
    fs::write(files.path("p.usdz"), "no archive").unwrap();
    fs::write(files.path("q.usdz"), package(&["x.usdz"], b"no archive")).unwrap();
    let outcome = files.read(&lenient()).unwrap();
    assert_eq!(
        findings(&outcome.diagnostics),
        [
            (DiagnosticKind::MalformedLayer, "/R0"),
            (DiagnosticKind::MalformedLayer, "/R1"),
        ]
    );
}

#[test]
fn file_that_is_named_but_not_opened_does_not_count() {
    let files =
        Files::with_root("def RectLight \"L\" { asset inputs:texture:file = @./large.exr@ }");
    fs::write(files.path("large.exr"), [0; 5000]).unwrap();
    let mut options = lenient();
    options.limits.max_file_bytes = 1000;
    let outcome = files.read(&options).unwrap();
    assert_eq!(
        findings(&outcome.diagnostics),
        [(DiagnosticKind::Unsupported, "/L")]
    );
}

#[test]
fn layer_above_a_limit_is_named_with_the_limit() {
    let files = Files::with_root("def \"R\" (references = @./large.usda@</P>) { }");
    files.write("large.usda", &" ".repeat(5000));
    let mut options = lenient();
    options.limits.max_file_bytes = 1000;
    let error = files.read(&options).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    assert_eq!(
        findings(error.diagnostics()),
        [(DiagnosticKind::AssetRefused, "/R")]
    );
    let message = error.diagnostics()[0].message();
    assert!(message.contains("large.usda"), "{message}");
    assert!(message.contains("max_file_bytes"), "{message}");
}
