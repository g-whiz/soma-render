use std::path::Path;

use crate::common::{soma, transcript};

const SCENE: &str = r#"#usda 1.0
def Camera "Camera"
{
    float2 clippingRange = (0.1, 100)
}
def Mesh "Triangle"
{
    uniform token subdivisionScheme = "none"
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
    point3f[] points = [(-1, -1, -5), (1, -1, -5), (0, 1, -5)]
}
"#;

const RENDER: [&str; 6] = [
    "render",
    "scene.usda",
    "--output",
    "image.exr",
    "--aov",
    "depth,normal-geometric",
];

fn render(directory: &Path, scene: &str, more: &[&str]) -> std::process::Output {
    std::fs::write(directory.join("scene.usda"), scene).unwrap();
    soma(&RENDER)
        .args(more)
        .current_dir(directory)
        .output()
        .unwrap()
}

#[test]
fn render_help_lists_the_options() {
    insta::assert_snapshot!(transcript(&soma(&["render", "--help"]).output().unwrap()));
}

#[test]
fn render_rejects_an_unknown_channel() {
    let arguments = ["render", "a.usda", "--output", "a.exr", "--aov", "depht"];
    insta::assert_snapshot!(transcript(&soma(&arguments).output().unwrap()));
}

#[test]
fn render_rejects_a_resolution_of_zero() {
    let directory = tempfile::tempdir().unwrap();
    let output = render(directory.path(), SCENE, &["--resolution", "0x10"]);
    insta::assert_snapshot!(transcript(&output));
}

#[test]
fn render_reports_a_scene_that_does_not_exist() {
    let directory = tempfile::tempdir().unwrap();
    let output = soma(&RENDER)
        .current_dir(directory.path())
        .output()
        .unwrap();
    insta::assert_snapshot!(transcript(&output));
}

#[test]
fn render_prints_every_problem_of_a_broken_scene() {
    let directory = tempfile::tempdir().unwrap();
    let scene = SCENE.replace("[0, 1, 2]", "[0, 1, 9]");
    insta::assert_snapshot!(transcript(&render(directory.path(), &scene, &[])));
}

#[test]
fn render_asks_for_a_camera_when_the_scene_has_several() {
    let directory = tempfile::tempdir().unwrap();
    let scene = format!("{SCENE}def Camera \"Other\"\n{{\n}}\n");
    let output = render(directory.path(), &scene, &[]);
    insta::assert_snapshot!(transcript(&output));
    assert!(!directory.path().join("image.exr").exists());
}

#[test]
fn render_rejects_an_asset_root_that_does_not_exist() {
    let directory = tempfile::tempdir().unwrap();
    let output = render(directory.path(), SCENE, &["--asset-root", "missing"]);
    insta::assert_snapshot!(transcript(&output));
}

#[test]
fn render_continues_after_a_problem_when_it_is_lenient() {
    let directory = tempfile::tempdir().unwrap();
    let broken = SCENE.replace("[0, 1, 2]", "[0, 1, 9]");
    let scene = format!("{broken}def Camera \"Other\"\n{{\n}}\n");
    let output = render(directory.path(), &scene, &["--lenient"]);
    insta::assert_snapshot!(transcript(&output));
}

#[test]
fn render_counts_the_problems_that_it_does_not_show() {
    let directory = tempfile::tempdir().unwrap();
    let meshes = (0..1003).map(|index| {
        format!(
            r#"def Mesh "Mesh{index}"
{{
    uniform token subdivisionScheme = "none"
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 9]
    point3f[] points = [(0, 0, 0)]
}}
"#
        )
    });
    let scene = format!("#usda 1.0\n{}", meshes.collect::<Vec<_>>().concat());
    let output = render(directory.path(), &scene, &[]);
    let errors = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        errors.lines().last().unwrap(),
        "error: 3 more problems of the scene are not shown"
    );
}

#[cfg(target_os = "linux")]
fn render_without_gpu(directory: &Path, output: &str) -> std::process::Output {
    std::fs::write(directory.join("scene.usda"), SCENE).unwrap();
    soma(&["render", "scene.usda", "--aov", "depth", "--output", output])
        .env("VK_DRIVER_FILES", "/tmp/no-such-driver.json")
        .env_remove("VK_ADD_DRIVER_FILES")
        .current_dir(directory)
        .output()
        .unwrap()
}

#[cfg(target_os = "linux")]
#[test]
fn render_reports_a_missing_output_directory_before_it_needs_a_gpu() {
    let directory = tempfile::tempdir().unwrap();
    let output = render_without_gpu(directory.path(), "missing/image.exr");
    insta::assert_snapshot!(transcript(&output));
}

#[cfg(target_os = "linux")]
#[test]
fn render_reports_an_output_link_without_a_target_before_it_needs_a_gpu() {
    let directory = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink("missing.exr", directory.path().join("image.exr")).unwrap();
    let output = render_without_gpu(directory.path(), "image.exr");
    insta::assert_snapshot!(transcript(&output));
}

#[cfg(target_os = "linux")]
#[test]
fn render_keeps_the_old_image_when_it_fails() {
    let directory = tempfile::tempdir().unwrap();
    let image = directory.path().join("image.exr");
    std::fs::write(&image, "old").unwrap();
    let output = render_without_gpu(directory.path(), "image.exr");
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(std::fs::read(&image).unwrap(), b"old");
    assert_eq!(directory.path().read_dir().unwrap().count(), 2);
}

mod gpu {
    use exr::prelude::{FlatSamples, read_first_flat_layer_from_file};
    use soma_render::gpu::{AdapterKind, GpuContext, GpuOptions};

    use super::{SCENE, render};

    #[test]
    fn gpu_render_writes_an_image_on_the_adapter_that_the_user_names() {
        let context = GpuContext::new(&GpuOptions::default()).unwrap();
        let directory = tempfile::tempdir().unwrap();
        let options = ["--resolution", "32x16", "--adapter", context.adapter_name()];
        let output = render(directory.path(), SCENE, &options);

        assert_eq!(output.stderr, b"");
        assert_eq!(output.status.code(), Some(0));
        assert_eq!(output.stdout, b"");
        let image = read_first_flat_layer_from_file(directory.path().join("image.exr")).unwrap();
        let layer = image.layer_data;
        assert_eq!((layer.size.0, layer.size.1), (32, 16));
        let channels = layer.channel_data.list;
        let names: Vec<String> = channels.iter().map(|it| it.name.to_string()).collect();
        assert_eq!(
            names,
            [
                "depth.Z",
                "normal-geometric.X",
                "normal-geometric.Y",
                "normal-geometric.Z"
            ]
        );
        let value = |channel: usize, column: usize, row: usize| {
            let FlatSamples::F32(values) = &channels[channel].sample_data else {
                panic!("{} does not hold 32-bit numbers", names[channel]);
            };
            values[row * 32 + column]
        };
        let centre = value(0, 16, 8);
        assert!((5.0..5.01).contains(&centre), "{centre}");
        assert_eq!([1, 2, 3].map(|axis| value(axis, 16, 8)), [0.0, 0.0, 1.0]);
        assert_eq!(value(0, 0, 0).to_bits(), f32::INFINITY.to_bits());
    }

    #[test]
    fn gpu_render_uses_a_software_renderer_only_when_it_is_named() {
        let context = GpuContext::new(&GpuOptions::default()).unwrap();
        let is_software = context.adapter_kind() == AdapterKind::Software;
        let directory = tempfile::tempdir().unwrap();
        let output = render(directory.path(), SCENE, &["--resolution", "8x8"]);
        let errors = String::from_utf8(output.stderr).unwrap();

        assert_eq!(output.status.code(), Some(if is_software { 3 } else { 0 }));
        assert_eq!(errors.contains("is a software renderer"), is_software);
        assert_eq!(directory.path().join("image.exr").exists(), !is_software);
    }
}
