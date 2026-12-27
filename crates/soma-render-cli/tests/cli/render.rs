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

const RENDER: [&str; 8] = [
    "render",
    "scene.usda",
    "--output",
    "image.exr",
    "--view",
    "depth",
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
fn render_rejects_an_unknown_view() {
    let arguments = ["render", "a.usda", "--output", "a.exr", "--view", "solid2"];
    insta::assert_snapshot!(transcript(&soma(&arguments).output().unwrap()));
}

#[test]
fn render_rejects_an_option_of_another_view_before_it_reads_the_scene() {
    let output = soma(&RENDER).args(["--samples", "4"]).output().unwrap();
    insta::assert_snapshot!(transcript(&output));
}

#[test]
fn render_rejects_too_many_samples_before_it_reads_the_scene() {
    let arguments = ["render", "a.usda", "--output", "a.exr"];
    let output = soma(&arguments)
        .args(["--samples", "16777217"])
        .output()
        .unwrap();
    insta::assert_snapshot!(transcript(&output));
}

#[test]
fn render_rejects_an_occlusion_distance_of_zero() {
    let arguments = ["render", "a.usda", "--output", "a.exr"];
    let output = soma(&arguments)
        .args(["--view", "occlusion", "--occlusion-distance", "0"])
        .output()
        .unwrap();
    insta::assert_snapshot!(transcript(&output));
}

#[test]
fn render_rejects_an_exposure_without_a_preview() {
    let arguments = ["render", "a.usda", "--output", "a.exr", "--exposure", "-1"];
    insta::assert_snapshot!(transcript(&soma(&arguments).output().unwrap()));
}

#[test]
fn render_rejects_a_resolution_of_zero() {
    let directory = tempfile::tempdir().unwrap();
    let output = render(directory.path(), SCENE, &["--resolution", "0x10"]);
    insta::assert_snapshot!(transcript(&output));
}

#[test]
fn render_rejects_a_region_outside_the_image_before_it_reads_the_scene() {
    let more = ["--resolution", "40x30", "--region", "30,5,11,2"];
    let output = soma(&RENDER).args(more).output().unwrap();
    insta::assert_snapshot!(transcript(&output));
}

#[test]
fn render_rejects_a_region_with_three_numbers() {
    let output = soma(&RENDER).args(["--region", "1,2,3"]).output().unwrap();
    insta::assert_snapshot!(transcript(&output));
}

#[test]
fn render_rejects_a_preview_that_replaces_the_image() {
    let directory = tempfile::tempdir().unwrap();
    let output = render(directory.path(), SCENE, &["--preview", "./image.exr"]);
    insta::assert_snapshot!(transcript(&output));
    assert_eq!(directory.path().read_dir().unwrap().count(), 1);
}

#[test]
fn render_reports_a_missing_directory_of_the_preview_before_it_reads_the_scene() {
    let directory = tempfile::tempdir().unwrap();
    let output = soma(&RENDER)
        .args(["--preview", "missing/image.png"])
        .current_dir(directory.path())
        .output()
        .unwrap();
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
fn render_rejects_a_node_that_cannot_be_replaced_before_it_reads_the_scene() {
    let directory = tempfile::tempdir().unwrap();
    let output = soma(&RENDER)
        .args(["--node", "ND_image_color3=a.slang:A"])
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

fn broken_meshes(count: usize) -> String {
    let meshes = (0..count).map(|index| {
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
    meshes.collect::<Vec<_>>().concat()
}

#[test]
fn render_counts_the_problems_that_it_does_not_show() {
    let directory = tempfile::tempdir().unwrap();
    let scene = format!("#usda 1.0\n{}", broken_meshes(1003));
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
    soma(&[
        "render",
        "scene.usda",
        "--view",
        "depth",
        "--output",
        output,
    ])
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
    use std::io::Read as _;
    use std::path::Path;
    use std::process::Stdio;

    use exr::meta::attribute::AttributeValue;
    use exr::prelude::{FlatSamples, Text, read_first_flat_layer_from_file};
    use soma_render::gpu::{AdapterKind, GpuContext, GpuOptions};

    use super::{RENDER, SCENE, broken_meshes, render, soma, transcript};

    const PIPE_CAPACITY: usize = 65_536;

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
    fn gpu_render_writes_a_region_and_a_preview_of_the_channel_of_the_view() {
        let context = GpuContext::new(&GpuOptions::default()).unwrap();
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("scene.usda"), SCENE).unwrap();
        let output = soma(&["render", "scene.usda", "--output", "ids.exr"])
            .args(["--view", "object", "--aov", "depth"])
            .args(["--preview", "ids.png"])
            .args(["--resolution", "32x16", "--region", "2,1,20,12"])
            .args(["--adapter", context.adapter_name()])
            .current_dir(directory.path())
            .output()
            .unwrap();
        assert_eq!(output.stderr, b"");
        assert_eq!(output.status.code(), Some(0));

        let image = read_first_flat_layer_from_file(directory.path().join("ids.exr")).unwrap();
        let display = image.attributes.display_window;
        assert_eq!((display.size.0, display.size.1), (32, 16));
        let layer = image.layer_data;
        assert_eq!((layer.size.0, layer.size.1), (20, 12));
        let position = layer.attributes.layer_position;
        assert_eq!((position.0, position.1), (2, 1));
        let FlatSamples::U32(ids) = &layer.channel_data.list[1].sample_data else {
            panic!("the identifiers are not whole numbers");
        };
        assert!(ids.contains(&0) && ids.contains(&1));

        let preview = image::open(directory.path().join("ids.png")).unwrap();
        let image::DynamicImage::ImageRgb8(preview) = preview else {
            panic!("the preview does not have 8 bits for each colour");
        };
        assert_eq!(preview.dimensions(), (20, 12));
        for (pixel, &id) in preview.pixels().zip(ids) {
            assert_eq!(pixel.0 == [0; 3], id == 0);
        }
    }

    const CHECKER: &str = r#"def Mesh "Square" (prepend apiSchemas = ["MaterialBindingAPI"])
{
    uniform token subdivisionScheme = "none"
    int[] faceVertexCounts = [4]
    int[] faceVertexIndices = [0, 1, 2, 3]
    point3f[] points = [(-9, -9, -4), (9, -9, -4), (9, 9, -4), (-9, 9, -4)]
    texCoord2f[] primvars:st = [(0, 0), (1, 0), (1, 1), (0, 1)] (interpolation = "vertex")
    rel material:binding = </Look>
}
def Material "Look"
{
    token outputs:mtlx:surface.connect = </Look/Surface.outputs:out>
    def Shader "Surface"
    {
        uniform token info:id = "ND_open_pbr_surface_surfaceshader"
        color3f inputs:base_color.connect = </Look/Checker.outputs:out>
        COAT
        token outputs:out
    }
    def Shader "Checker"
    {
        uniform token info:id = "ND_checkerboard_color3"
        color3f inputs:color1 = (1, 0, 0)
        color3f inputs:color2 = (0, 0, 1)
        float2 inputs:uvtiling = (2, 2)
        color3f outputs:out
    }
}
"#;

    fn render_checker(directory: &Path, coat: &str, more: &[&str]) -> std::process::Output {
        let context = GpuContext::new(&GpuOptions::default()).unwrap();
        let scene = format!("{SCENE}{}", CHECKER.replace("COAT", coat));
        std::fs::write(directory.join("scene.usda"), scene).unwrap();
        soma(&["render", "scene.usda", "--output", "image.exr"])
            .args(["--resolution", "32x16"])
            .args(["--adapter", context.adapter_name()])
            .args(more)
            .current_dir(directory)
            .output()
            .unwrap()
    }

    #[test]
    fn gpu_render_shows_a_texture_in_the_solid_view_and_its_preview() {
        let directory = tempfile::tempdir().unwrap();
        let more = ["--solid-color", "texture", "--preview", "image.png"];
        let output = render_checker(directory.path(), "", &more);
        assert_eq!(output.stderr, b"");
        assert_eq!(output.status.code(), Some(0));

        let image = read_first_flat_layer_from_file(directory.path().join("image.exr")).unwrap();
        let channels = image.layer_data.channel_data.list;
        let names: Vec<String> = channels.iter().map(|it| it.name.to_string()).collect();
        assert_eq!(names, ["B", "G", "R"]);
        let preview = image::open(directory.path().join("image.png")).unwrap();
        let preview = preview.into_rgb8();
        for (column, row, is_red) in [(2, 2, true), (2, 13, false), (29, 2, false), (29, 13, true)]
        {
            let [red, green, blue] = preview.get_pixel(column, row).0;
            assert_eq!([red > 180, green > 0, blue > 180], [is_red, false, !is_red]);
        }
    }

    #[test]
    fn gpu_render_uses_the_samples_the_seed_and_the_exposure() {
        let shown = |samples: &str, seed: &str, exposure: &str| {
            let directory = tempfile::tempdir().unwrap();
            let sampling = ["--samples", samples, "--seed", seed];
            let preview = ["--preview", "image.png", "--exposure", exposure];
            let view = ["--view", "wireframe", "--solid-color", "object"];
            let more = [sampling, preview, view].concat();
            let output = render_checker(directory.path(), "", &more);
            assert_eq!(output.stderr, b"");
            assert_eq!(output.status.code(), Some(0));

            let path = directory.path().join("image.exr");
            let layer = read_first_flat_layer_from_file(path).unwrap().layer_data;
            let attributes = &layer.attributes.other;
            assert_eq!(
                attributes[&Text::from("soma.samples")],
                AttributeValue::I32(samples.parse().unwrap())
            );
            assert_eq!(
                attributes[&Text::from("soma.seed")],
                AttributeValue::Text(seed.into())
            );
            let colors: Vec<_> = layer.channel_data.list.into_iter().collect();
            let red = match &colors[2].sample_data {
                FlatSamples::F32(values) => values.clone(),
                other => panic!("the colours are not 32-bit numbers: {other:?}"),
            };
            let preview = image::open(directory.path().join("image.png")).unwrap();
            (red, preview.into_rgb8())
        };
        let (red, preview) = shown("1", "3", "0");
        assert_ne!(red, shown("2", "3", "0").0);
        assert_ne!(red, shown("1", "4294967295", "0").0);

        let (same, brighter) = shown("1", "3", "1");
        assert_eq!(red, same);
        let [before, after] = [&preview, &brighter].map(|it| it.get_pixel(2, 2).0[0]);
        assert!(before > 0 && after > before, "{before} {after}");
    }

    #[test]
    fn gpu_render_shows_the_node_of_a_file_in_place_of_the_checkerboard() {
        let directory = tempfile::tempdir().unwrap();
        let stripes = include_str!("../../../soma-render/src/gpu/testdata/stripes.slang");
        std::fs::write(directory.path().join("stripes.slang"), stripes).unwrap();
        let more = [
            "--solid-color",
            "texture",
            "--preview",
            "image.png",
            "--node",
            "ND_checkerboard_color3=stripes.slang:Stripes",
        ];
        let output = render_checker(directory.path(), "", &more);
        assert_eq!(output.stderr, b"");
        assert_eq!(output.status.code(), Some(0));

        let preview = image::open(directory.path().join("image.png")).unwrap();
        let preview = preview.into_rgb8();
        let is_red = |column, row| {
            let [red, _, blue] = preview.get_pixel(column, row).0;
            red > blue
        };
        for column in [2, 29] {
            assert_eq!(is_red(column, 2), is_red(column, 13), "{column}");
        }
        let reds = (0..32).filter(|&column| is_red(column, 2)).count();
        assert!((8..=24).contains(&reds), "{reds}");
    }

    #[test]
    fn gpu_render_writes_no_image_when_the_node_file_does_not_compile() {
        let directory = tempfile::tempdir().unwrap();
        let stripes = include_str!("../../../soma-render/src/gpu/testdata/stripes.slang");
        let broken = stripes.replace("inputs.tiling", "inputs.scale");
        std::fs::write(directory.path().join("stripes.slang"), broken).unwrap();
        let node = "ND_checkerboard_color3=stripes.slang:Stripes";
        let output = render_checker(directory.path(), "", &["--node", node]);
        assert_eq!(output.status.code(), Some(1));
        let message = String::from_utf8(output.stderr).unwrap();
        assert!(message.contains("stripes.slang:7:46"), "{message}");
        assert!(!directory.path().join("image.exr").exists());
    }

    #[test]
    fn gpu_render_lists_what_a_material_needs_unless_it_is_replaced() {
        let directory = tempfile::tempdir().unwrap();
        let coat = "float inputs:coat_weight = 0.5";
        let more = ["--view", "wireframe", "--solid-color", "texture"];
        let output = render_checker(directory.path(), coat, &more);
        insta::assert_snapshot!(transcript(&output));
        assert!(!directory.path().join("image.exr").exists());

        let more = [more.as_slice(), &["--default-material"]].concat();
        let output = render_checker(directory.path(), coat, &more);
        assert_eq!(output.stderr, b"");
        assert_eq!(output.status.code(), Some(0));
    }

    #[test]
    fn gpu_render_reports_that_only_the_preview_was_not_written() {
        let context = GpuContext::new(&GpuOptions::default()).unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = |name: &str| directory.path().join(name);
        std::fs::create_dir(path("previews")).unwrap();
        let scene = format!("{SCENE}{}", broken_meshes(1000));
        std::fs::write(path("scene.usda"), scene).unwrap();
        let mut child = soma(&RENDER)
            .args(["--preview", "previews/image.png", "--lenient"])
            .args(["--resolution", "8x8", "--adapter", context.adapter_name()])
            .current_dir(directory.path())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();

        let mut errors = child.stderr.take().unwrap();
        errors.read_exact(&mut [0]).unwrap();
        std::fs::remove_dir(path("previews")).unwrap();
        let mut text = String::new();
        errors.read_to_string(&mut text).unwrap();

        assert!(text.len() > PIPE_CAPACITY, "{}", text.len());
        assert_eq!(child.wait().unwrap().code(), Some(4));
        let end = text.find("error: the image").unwrap();
        assert_eq!(
            &text[end..],
            "error: the image was written to \"image.exr\", but the preview was not\n\
             caused by: cannot write the image: the file \"previews/image.png\" cannot be written\n\
             caused by: the directory \"previews\" does not exist\n"
        );
        assert!(path("image.exr").exists());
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
