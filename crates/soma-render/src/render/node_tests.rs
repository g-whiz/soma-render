mod gpu {
    use std::num::NonZeroU32;

    use slango::Buffer;
    use tempfile::TempDir;

    use crate::ErrorKind;
    use crate::math::{Rgb, Vec2, Vec3};
    use crate::node::{NodeFile, NodeLibrary};
    use crate::render::grid::round;
    use crate::render::spectrum::{SpectrumRecord, reference};
    use crate::render::testing::{at, camera, connection, context, layer, material, node, scene};
    use crate::render::{
        Channel, ColorMode, PassStatus, Render, RenderTarget, SolidColoring, View, WavelengthCount,
        texture_check,
    };
    use crate::scene::{CameraId, Input, Interpolation, Mesh, Scene, Value};

    const STRIPES: &str = include_str!("../gpu/testdata/stripes.slang");
    const BLEND: &str = include_str!("../gpu/testdata/blend.slang");
    const FILTER: &str = include_str!("../gpu/testdata/filter.slang");
    const COLOR1: [f32; 3] = [0.75, 0.25, 0.5];
    const COLOR2: [f32; 3] = [0.125, 0.5, 1.0];
    const TILING: f64 = 3.0;
    const OFFSET: f64 = 0.2;

    fn textured_square() -> (Scene, CameraId) {
        let points = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
        let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let mesh = Mesh::builder(
            points.map(|[x, y]| Vec3 { x, y, z: -1.0 }).to_vec(),
            vec![4],
            vec![0, 1, 2, 3],
        )
        .uvs(
            Interpolation::PerPoint,
            uvs.map(|[x, y]| Vec2 { x, y }).to_vec(),
        )
        .build()
        .unwrap();
        let (mut scene, camera) = scene(&[(mesh, at([0.0; 3]))], camera());
        let color = |[r, g, b]: [f32; 3]| Input::Value(Value::Color(Rgb { r, g, b }));
        let pair = |x, y| Input::Value(Value::Vec2(Vec2 { x, y }));
        let nodes = vec![
            node(
                "surface",
                "ND_open_pbr_surface_surfaceshader",
                &[("base_color", connection(1, "out"))],
            ),
            node(
                "checker",
                "ND_checkerboard_color3",
                &[
                    ("color1", color(COLOR1)),
                    ("color2", color(COLOR2)),
                    ("uvtiling", pair(3.0, 5.0)),
                    ("uvoffset", pair(0.2, 0.7)),
                ],
            ),
        ];
        let (object, _) = scene.objects().next().unwrap();
        let mut edit = scene.edit();
        let look = edit.add_material(material("look", nodes, "out")).unwrap();
        edit.set_object_materials(object, vec![Some(look)]).unwrap();
        edit.commit().unwrap();
        (scene, camera)
    }

    fn library(directory: &TempDir, text: &str) -> NodeLibrary {
        let path = directory.path().join("stripes.slang");
        std::fs::write(&path, text).unwrap();
        let mut nodes = NodeLibrary::new();
        let file = NodeFile::new(path, "Stripes").unwrap();
        nodes.replace("ND_checkerboard_color3", file).unwrap();
        nodes
    }

    fn target(camera: CameraId, view: View) -> RenderTarget {
        let mut target = RenderTarget::new(camera);
        target.film.resolution = [64, 48].map(|side| NonZeroU32::new(side).unwrap());
        target.kernel = view.into();
        target.sampling.samples = NonZeroU32::new(2).unwrap();
        target
    }

    #[test]
    fn gpu_render_shows_the_node_of_a_file_with_the_inputs_of_the_original() {
        let directory = tempfile::tempdir().unwrap();
        let nodes = library(&directory, STRIPES);
        let (scene, camera) = textured_square();
        let mut target = target(camera, View::Channel(Channel::BaseColor));
        target.aovs = vec![Channel::Uv];
        let context = context();
        let mut render = Render::new(&context, &scene, &target, &nodes).unwrap();
        while render.render_pass().unwrap() != PassStatus::Finished {}
        let image = render.read_image().unwrap();

        let mut counts = [0, 0];
        for (color, uv) in layer(&image, Channel::BaseColor)
            .iter()
            .zip(layer(&image, Channel::Uv))
        {
            let position = f64::from(f32::from_bits(uv[0])) * TILING - OFFSET;
            let part = position - position.floor();
            if (part - 0.5).abs() < 1.0e-4 || !(1.0e-4..0.9999).contains(&part) {
                continue;
            }
            let is_second = part >= 0.5;
            let expected = if is_second { COLOR2 } else { COLOR1 };
            assert_eq!(color[..3], expected.map(f32::to_bits), "{position}");
            counts[usize::from(is_second)] += 1;
        }
        println!("{counts:?} pixels of each colour");
        assert!(counts.iter().all(|&count| count > 500), "{counts:?}");
    }

    #[test]
    fn gpu_render_keeps_the_node_when_the_file_changes_between_two_passes() {
        let directory = tempfile::tempdir().unwrap();
        let nodes = library(&directory, STRIPES);
        let (scene, camera) = textured_square();
        let view = View::Solid {
            coloring: SolidColoring::Texture,
        };
        let context = context();
        let target = target(camera, view);
        let mut render = Render::new(&context, &scene, &target, &nodes).unwrap();
        render.render_pass().unwrap();
        library(&directory, "nothing");
        assert_eq!(
            render.render_pass().unwrap(),
            PassStatus::Added { samples: 2 }
        );
        let error = Render::new(&context, &scene, &target, &nodes).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidNode);
    }

    fn base_color(render: &mut Render<'_>) -> Vec<[u32; 4]> {
        while render.render_pass().unwrap() != PassStatus::Finished {}
        layer(&render.read_image().unwrap(), Channel::BaseColor).to_vec()
    }

    #[test]
    fn gpu_render_uses_the_file_that_it_checked_when_the_file_changes_before_the_first_pass() {
        let directory = tempfile::tempdir().unwrap();
        let nodes = library(&directory, STRIPES);
        let (scene, camera) = textured_square();
        let context = context();
        let target = target(camera, View::Channel(Channel::BaseColor));
        let expected = base_color(&mut Render::new(&context, &scene, &target, &nodes).unwrap());

        let changed = STRIPES.replace("< 0.5", "< limit");
        for text in [
            format!("uniform float limit;\n{changed}"),
            format!("static const float limit = 0.0;\n{changed}"),
        ] {
            library(&directory, STRIPES);
            let mut render = Render::new(&context, &scene, &target, &nodes).unwrap();
            library(&directory, &text);
            assert!(base_color(&mut render) == expected, "{text}");
        }
        let mut render = Render::new(&context, &scene, &target, &nodes).unwrap();
        assert_ne!(base_color(&mut render), expected);
    }

    #[test]
    fn gpu_render_new_reports_mistakes_as_the_check_does() {
        let directory = tempfile::tempdir().unwrap();
        let (scene, camera) = textured_square();
        let context = context();
        let target = target(camera, View::Channel(Channel::BaseColor));
        let recursive = STRIPES.replace(
            "        bool",
            "        if (position > 9.0)\n            return Stripes.evaluate<C>(inputs, point, domain);\n        bool",
        );
        for (text, expected) in [
            (
                STRIPES.replace("inputs.tiling", "inputs.scale"),
                "stripes.slang:7:46",
            ),
            (format!("{STRIPES}uniform float width;"), "`width`"),
            (recursive, "stripes.slang:"),
        ] {
            let nodes = library(&directory, &text);
            let error = Render::new(&context, &scene, &target, &nodes).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidNode);
            assert!(error.to_string().contains(expected), "{error}");
        }
    }

    fn mix(amount: f32) -> [f32; 3] {
        [0, 1, 2].map(|index| COLOR1[index] * (1.0 - amount) + COLOR2[index] * amount)
    }

    fn filtered(amount: f32) -> [f32; 3] {
        let edge = |nm: f64| round(0.25 + 0.5 * (0.01 * (nm - 500.0)).clamp(0.0, 1.0));
        reference::rgb_under_daylight(edge, 20).map(|component| amount * round(component))
    }

    #[test]
    fn gpu_nodes_show_the_same_colours_in_every_build() {
        const TOLERANCE: f64 = 1.0e-4;
        const NUMBERS: u16 = 4096;

        let directory = tempfile::tempdir().unwrap();
        let file = |name: &str, text: &str| {
            let path = directory.path().join(format!("{name}.slang"));
            std::fs::write(&path, text).unwrap();
            NodeFile::new(path, name).unwrap()
        };
        let nodes = [
            (None, [COLOR2, COLOR1, COLOR1]),
            (Some(file("Stripes", STRIPES)), [COLOR1, COLOR2, COLOR2]),
            (
                Some(file("Blend", BLEND)),
                [mix(0.125), mix(0.75), mix(0.25)],
            ),
            (
                Some(file("Filter", FILTER)),
                [0.125, 0.75, 0.25].map(filtered),
            ),
        ];
        let points: Vec<[f32; 4]> = [[0.125, 0.25], [0.75, 0.25], [0.25, 0.75]]
            .into_iter()
            .flat_map(|[u, v]| {
                let count = f32::from(NUMBERS);
                (0..NUMBERS).map(move |index| [u, v, (f32::from(index) + 0.5) / count, 0.0])
            })
            .collect();
        let context = context();
        let points_buffer = Buffer::from_slice(context.device(), &points).unwrap();
        let results = Buffer::<[f32; 4]>::zeroed(context.device(), points.len()).unwrap();
        let color = |[r, g, b]: [f32; 3]| Rgb { r, g, b };
        let color1 = SpectrumRecord::reflectance(color(COLOR1)).unwrap();
        let color2 = SpectrumRecord::reflectance(color(COLOR2)).unwrap();
        let light = SpectrumRecord::emission(color([1.0; 3]), None).unwrap();
        let spectral = [1, 4, 8].map(|count| ColorMode::Spectral {
            wavelengths: WavelengthCount::new(count).unwrap(),
        });
        let mut largest = 0.0_f64;
        for mode in std::iter::once(ColorMode::Rgb).chain(spectral) {
            for (node, expected) in &nodes {
                let module = context
                    .load_kernel(&texture_check(mode), node.as_ref())
                    .unwrap();
                module
                    .kernel("checkTexture")
                    .unwrap()
                    .call()
                    .bind("inputs.points", &points_buffer)
                    .set("inputs.color1.coefficients", color1.coefficients)
                    .set("inputs.color1.rgb", color1.rgb)
                    .set("inputs.color2.coefficients", color2.coefficients)
                    .set("inputs.color2.rgb", color2.rgb)
                    .set("inputs.light.coefficients", light.coefficients)
                    .set("inputs.light.rgb", light.rgb)
                    .set("inputs.tiling", [2.0_f32, 2.0])
                    .set("inputs.offset", [0.0_f32, 0.0])
                    .bind("outputs.colors", &results)
                    .dispatch([u32::try_from(points.len()).unwrap(), 1, 1])
                    .unwrap();
                let found = results.read().unwrap();
                for (samples, expected) in found.chunks(NUMBERS.into()).zip(expected) {
                    for (index, &expected) in expected.iter().enumerate() {
                        let sum: f64 = samples.iter().map(|it| f64::from(it[index])).sum();
                        let error = (sum / f64::from(NUMBERS) - f64::from(expected)).abs();
                        assert!(
                            error <= TOLERANCE,
                            "{mode}, {node:?}, {expected}: {error:e}"
                        );
                        largest = largest.max(error);
                    }
                }
            }
        }
        println!("largest error {largest:e}, margin {}", TOLERANCE / largest);
        assert!(largest * 8.0 <= TOLERANCE, "{largest:e}");
    }
}
