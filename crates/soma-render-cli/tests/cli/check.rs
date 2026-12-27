use std::path::Path;

#[cfg(target_os = "linux")]
use crate::common::full_device;
use crate::common::{soma, transcript};

const STRIPES: &str = include_str!("../../../soma-render/src/gpu/testdata/stripes.slang");
const NODE: &str = "ND_checkerboard_color3=stripes.slang:Stripes";

const SCENE: &str = r#"#usda 1.0
def Mesh "Triangle" (prepend apiSchemas = ["MaterialBindingAPI"])
{
    uniform token subdivisionScheme = "none"
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
    point3f[] points = [(-1, -1, -5), (1, -1, -5), (0, 1, -5)]
    rel material:binding = </Look>
}
def Material "Look"
{
    token outputs:mtlx:surface.connect = </Look/Surface.outputs:out>
    def Shader "Surface"
    {
        uniform token info:id = "ND_open_pbr_surface_surfaceshader"
        color3f inputs:base_color.connect = </Look/Checker.outputs:out>
        token outputs:out
    }
    def Shader "Checker"
    {
        uniform token info:id = "ND_checkerboard_color3"
        color3f outputs:out
    }
}
"#;

fn check(directory: &Path, scene: &str, node: &str, more: &[&str]) -> String {
    std::fs::write(directory.join("scene.usda"), scene).unwrap();
    std::fs::write(directory.join("stripes.slang"), node).unwrap();
    let output = soma(&["check", "scene.usda"])
        .args(more)
        .env("VK_DRIVER_FILES", "/tmp/no-such-driver.json")
        .env_remove("VK_ADD_DRIVER_FILES")
        .current_dir(directory)
        .output()
        .unwrap();
    let real = directory.canonicalize().unwrap();
    transcript(&output)
        .replace(real.to_str().unwrap(), "/nodes")
        .replace(directory.to_str().unwrap(), "/nodes")
}

#[test]
fn check_help_lists_the_options() {
    insta::assert_snapshot!(transcript(&soma(&["check", "--help"]).output().unwrap()));
}

#[test]
fn check_names_what_it_checked_and_needs_no_gpu() {
    let directory = tempfile::tempdir().unwrap();
    insta::assert_snapshot!(check(directory.path(), SCENE, "", &[]));
}

#[test]
fn check_names_the_node_file_when_there_is_one() {
    let directory = tempfile::tempdir().unwrap();
    let more = ["--node", NODE];
    insta::assert_snapshot!(check(directory.path(), SCENE, STRIPES, &more));
}

#[test]
fn check_compiles_a_node_file_for_the_chosen_colours_only() {
    let directory = tempfile::tempdir().unwrap();
    let node = STRIPES.replace(
        "bool",
        "static_assert(C is Rgb, \"it needs RGB\");\n        bool",
    );
    let rgb = ["--node", NODE, "--color", "rgb"];
    insta::assert_snapshot!(check(directory.path(), SCENE, &node, &rgb));
    let spectral = ["--node", NODE, "--wavelengths", "1"];
    let output = check(directory.path(), SCENE, &node, &spectral);
    assert!(output.starts_with("status: 1\n"), "{output}");
    for part in [
        "does not compile for spectral colours with 1 wavelength with the type `Stripes`",
        "--> /nodes/stripes.slang:8:",
        "it needs RGB",
    ] {
        assert!(output.contains(part), "{output}");
    }
}

#[test]
fn check_rejects_wavelengths_that_it_cannot_use() {
    for more in [
        ["--wavelengths", "9"].as_slice(),
        &["--color", "rgb", "--wavelengths", "2"],
    ] {
        let arguments = [["check", "a.usda"].as_slice(), more].concat();
        insta::assert_snapshot!(transcript(&soma(&arguments).output().unwrap()));
    }
}

#[test]
fn check_lists_what_a_material_needs() {
    let directory = tempfile::tempdir().unwrap();
    let scene = SCENE.replace(
        "        token outputs:out\n    }\n    def Shader \"Checker\"",
        "        float inputs:coat_weight = 0.5\n        token outputs:out\n    }\n    def Shader \"Checker\"",
    );
    insta::assert_snapshot!(check(directory.path(), &scene, "", &[]));
}

#[test]
fn check_does_not_claim_to_check_materials_that_it_replaces() {
    let directory = tempfile::tempdir().unwrap();
    let scene = SCENE.replace("ND_checkerboard_color3", "ND_unknown");
    insta::assert_snapshot!(check(directory.path(), &scene, "", &["--default-material"]));
}

#[test]
fn check_shows_a_mistake_at_its_line_in_the_node_file() {
    let directory = tempfile::tempdir().unwrap();
    let node = STRIPES.replace("inputs.tiling", "inputs.scale");
    insta::assert_snapshot!(check(directory.path(), SCENE, &node, &["--node", NODE]));
}

#[test]
fn check_reports_a_type_without_the_interface() {
    let directory = tempfile::tempdir().unwrap();
    let node = STRIPES.replace(" : ITexture", "");
    insta::assert_snapshot!(check(directory.path(), SCENE, &node, &["--node", NODE]));
}

#[test]
fn check_reports_a_type_that_the_file_does_not_have() {
    let directory = tempfile::tempdir().unwrap();
    let more = ["--node", "ND_checkerboard_color3=stripes.slang:Stripe"];
    insta::assert_snapshot!(check(directory.path(), SCENE, STRIPES, &more));
}

#[test]
fn check_reports_a_shader_parameter_of_a_node_file() {
    let directory = tempfile::tempdir().unwrap();
    let node = format!("{STRIPES}uniform float width;\n");
    insta::assert_snapshot!(check(directory.path(), SCENE, &node, &["--node", NODE]));
}

#[test]
fn check_reports_a_node_file_that_does_not_exist() {
    let directory = tempfile::tempdir().unwrap();
    let more = ["--node", "ND_checkerboard_color3=missing.slang:Stripes"];
    insta::assert_snapshot!(check(directory.path(), SCENE, "", &more));
}

#[test]
fn check_rejects_a_node_that_cannot_be_replaced() {
    let arguments = ["check", "a.usda", "--node", "ND_image_color3=a.slang:A"];
    insta::assert_snapshot!(transcript(&soma(&arguments).output().unwrap()));
}

#[test]
fn check_rejects_two_files_for_one_node() {
    let first = "ND_checkerboard_color3=/tmp/a.slang:A";
    let second = "ND_checkerboard_color3=/tmp/b.slang:B";
    let arguments = ["check", "a.usda", "--node", first, "--node", second];
    insta::assert_snapshot!(transcript(&soma(&arguments).output().unwrap()));
}

#[test]
fn check_rejects_a_node_without_a_type() {
    let arguments = [
        "check",
        "a.usda",
        "--node",
        "ND_checkerboard_color3=a.slang",
    ];
    insta::assert_snapshot!(transcript(&soma(&arguments).output().unwrap()));
}

#[cfg(target_os = "linux")]
#[test]
fn check_reports_that_standard_output_is_full() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("scene.usda"), SCENE).unwrap();
    let output = soma(&["check", "scene.usda"])
        .stdout(full_device())
        .current_dir(directory.path())
        .output()
        .unwrap();
    insta::assert_snapshot!(transcript(&output));
}
