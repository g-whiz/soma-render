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

mod gpu {
    use soma_render::gpu::{AdapterKind, GpuContext, GpuOptions};

    use super::{SCENE, render};

    const EXR_MAGIC: [u8; 4] = [0x76, 0x2f, 0x31, 0x01];

    #[test]
    fn gpu_render_writes_an_image_on_the_adapter_that_the_user_names() {
        let context = GpuContext::new(&GpuOptions::default()).unwrap();
        let directory = tempfile::tempdir().unwrap();
        let options = ["--resolution", "32x16", "--adapter", context.adapter_name()];
        let output = render(directory.path(), SCENE, &options);

        assert_eq!(output.stderr, b"");
        assert_eq!(output.status.code(), Some(0));
        assert_eq!(output.stdout, b"");
        let image = std::fs::read(directory.path().join("image.exr")).unwrap();
        assert!(image.starts_with(&EXR_MAGIC));
        for name in ["depth.Z", "normal-geometric.X"] {
            let name = name.as_bytes();
            assert!(image.windows(name.len()).any(|window| window == name));
        }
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
