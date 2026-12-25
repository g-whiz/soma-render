use std::fmt::Write as _;
use std::fs;

use soma_render_usd::{DiagnosticKind, ErrorKind, Limits, ReadOptions};

use crate::common::{Files, TRIANGLE, lenient};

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

    let files = Files::with_root(
        "def DomeLight \"A\" { asset inputs:texture:file = @./i.png@ }\ndef DomeLight \"B\" { asset inputs:texture:file = @./i.png@ }",
    );
    fs::write(files.path("i.png"), [0; 100]).unwrap();
    check_limit(&files, "max_scene_bytes", |limits, fits| {
        limits.max_scene_bytes = if fits { 100 } else { 99 };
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
        limits.max_depth = if fits { 22 } else { 21 };
    });
}
