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
        CancelToken, Channel, ColorMode, PassStatus, PathTracingSettings, Render, RenderTarget,
        SolidColoring, View, Warning, WavelengthCount, texture_check,
    };
    use crate::scene::{
        CameraId, Emission, Input, Interpolation, Light, LightShape, Mesh, Normalization, Scene,
        Transform, Value,
    };

    const STRIPES: &str = include_str!("../gpu/testdata/stripes.slang");
    const BLEND: &str = include_str!("../gpu/testdata/blend.slang");
    const FILTER: &str = include_str!("../gpu/testdata/filter.slang");
    const COLOR1: [f32; 3] = [0.75, 0.25, 0.5];
    const COLOR2: [f32; 3] = [0.125, 0.5, 1.0];
    const TILING: f64 = 3.0;
    const OFFSET: f64 = 0.2;

    fn textured_square(base_weight: f32) -> (Scene, CameraId) {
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
                &[
                    ("base_weight", Input::Value(Value::Float(base_weight))),
                    ("specular_weight", Input::Value(Value::Float(0.0))),
                    ("base_color", connection(1, "out")),
                ],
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
        let (scene, camera) = textured_square(1.0);
        let mut target = target(camera, View::Channel(Channel::BaseColor));
        target.aovs = vec![Channel::Uv];
        let context = context();
        let mut render = Render::new(&context, &scene, &target, &nodes).unwrap();
        while render.render_pass(&CancelToken::new()).unwrap() != PassStatus::Finished {}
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

    fn lit_square(base_weight: f32) -> (Scene, CameraId) {
        let (mut scene, camera) = textured_square(base_weight);
        let mut edit = scene.edit();
        edit.add_light(Light {
            name: "sun".into(),
            transform: Transform::new(at([0.0; 3])).unwrap(),
            shape: LightShape::Distant { angle_degrees: 0.0 },
            emission: Emission {
                color: Rgb {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                },
                scale: std::f32::consts::PI,
                temperature_kelvin: None,
                normalization: Normalization::None,
            },
        })
        .unwrap();
        edit.commit().unwrap();
        (scene, camera)
    }

    #[test]
    fn gpu_path_tracer_lights_the_node_of_a_file() {
        const BASE_WEIGHT: f32 = 0.5;

        let directory = tempfile::tempdir().unwrap();
        let nodes = library(&directory, STRIPES);
        let (scene, camera) = lit_square(BASE_WEIGHT);
        let mut target = target(camera, View::default());
        target.kernel = PathTracingSettings {
            color: ColorMode::Rgb,
            max_depth: 1,
        }
        .into();
        target.sampling.samples = NonZeroU32::MIN;
        let context = context();
        let mut render = Render::new(&context, &scene, &target, &nodes).unwrap();
        while render.render_pass(&CancelToken::new()).unwrap() != PassStatus::Finished {}
        let pixels = render.read_image().unwrap().colors.unwrap().pixels;

        let is_lit = |pixel: &[u32; 4], color: [f32; 3]| {
            pixel
                .iter()
                .zip(color)
                .all(|(bits, value)| (f32::from_bits(*bits) - BASE_WEIGHT * value).abs() < 1.0e-6)
        };
        let counts = [COLOR1, COLOR2]
            .map(|color| pixels.iter().filter(|pixel| is_lit(pixel, color)).count());
        println!("{counts:?} pixels of each colour");
        assert!(counts.iter().all(|&count| count > 500), "{counts:?}");
        assert_eq!(counts[0] + counts[1], pixels.len());
    }

    #[test]
    fn gpu_path_tracer_keeps_its_lobe_when_a_node_file_exports_another_one() {
        const BLACK: &str = "import soma.bsdf;

struct Black<C : IColor> : ISurfaceBsdf<C>
{
    static This fromSurface(SurfaceInputs<C> surface, SpecularAlbedo albedo, float3 outgoing) { return {}; }
    C evaluate(float3 incoming) { return C.constant(0.0); }
    C pdf(float3 incoming) { return C.constant(1.0); }
    BsdfSample<C> sample(float4 random) { return {}; }
}

export struct SceneBsdf : ISurfaceBsdf<SceneColor> = Black<SceneColor>;
";

        let directory = tempfile::tempdir().unwrap();
        let (scene, camera) = lit_square(1.0);
        let context = context();
        for color in [ColorMode::Rgb, ColorMode::default()] {
            let mut target = target(camera, View::default());
            target.kernel = PathTracingSettings {
                color,
                max_depth: 1,
            }
            .into();
            let pixels = |text: &str| {
                let nodes = library(&directory, text);
                let mut render = Render::new(&context, &scene, &target, &nodes).unwrap();
                while render.render_pass(&CancelToken::new()).unwrap() != PassStatus::Finished {}
                render.read_image().unwrap().colors.unwrap().pixels
            };
            let expected = pixels(STRIPES);
            assert!(expected.iter().all(|pixel| pixel[..3] != [0; 3]));

            let chosen = color.shader_type();
            for color_choice in [
                format!("extern struct SceneColor : IColor = {chosen};"),
                format!("import soma.path;\nexport struct SceneColor : IColor = {chosen};"),
            ] {
                let image = pixels(&format!("{STRIPES}{BLACK}{color_choice}\n"));
                assert!(image == expected, "{color:?}, {color_choice}");
            }
        }
    }

    #[test]
    fn gpu_invalid_samples_are_black_and_counted() {
        let directory = tempfile::tempdir().unwrap();
        let context = context();
        let broken = STRIPES.replace(
            "return C.evaluate(inputs.color1, domain);",
            "uint invalid[3] = { 0x7FC00000, 0x7F800000, 0x74800000 };\n\
             return C.constant(asfloat(invalid[int(6.0 * frac(position))]));",
        );
        assert_ne!(broken, STRIPES);
        let nodes = library(&directory, &broken);
        let (scene, camera) = lit_square(1.0);
        let coloring = SolidColoring::Texture;
        let mut target = target(camera, View::Solid { coloring });
        let mut render = Render::new(&context, &scene, &target, &nodes).unwrap();
        while render.render_pass(&CancelToken::new()).unwrap() != PassStatus::Finished {}
        let [Warning::InvalidSamples { count: of_view }] = *render.warnings() else {
            panic!("{:?}", render.warnings());
        };
        assert!(of_view > 1000, "{of_view}");

        target.kernel = PathTracingSettings::default().into();
        target.aovs = vec![Channel::Invalid, Channel::Samples];
        let mut render = Render::new(&context, &scene, &target, &nodes).unwrap();
        render.render_pass(&CancelToken::new()).unwrap();
        let [Warning::InvalidSamples { count: first }] = *render.warnings() else {
            panic!("{:?}", render.warnings());
        };
        render.render_pass(&CancelToken::new()).unwrap();
        let image = render.read_image().unwrap();
        let invalid = layer(&image, Channel::Invalid);
        let total: u64 = invalid.iter().map(|pixel| u64::from(pixel[0])).sum();
        assert_eq!(
            render.warnings(),
            [Warning::InvalidSamples { count: total }]
        );
        assert!(first > 500 && total > first, "{first} and {total}");
        let samples = layer(&image, Channel::Samples);
        assert!(samples.iter().all(|pixel| pixel[0] == 2));
        let colors = image.colors.as_ref().unwrap();
        for (&[red, green, blue, _], invalid) in colors.pixels.iter().zip(invalid) {
            let color = [red, green, blue].map(f32::from_bits);
            assert!(color.iter().all(|value| value.is_finite()));
            assert_eq!(invalid[0] == 2, [red, green, blue] == [0; 3]);
        }
    }

    #[test]
    fn gpu_render_keeps_the_node_when_the_file_changes_between_two_passes() {
        let directory = tempfile::tempdir().unwrap();
        let nodes = library(&directory, STRIPES);
        let (scene, camera) = textured_square(1.0);
        let view = View::Solid {
            coloring: SolidColoring::Texture,
        };
        let context = context();
        let target = target(camera, view);
        let mut render = Render::new(&context, &scene, &target, &nodes).unwrap();
        render.render_pass(&CancelToken::new()).unwrap();
        library(&directory, "nothing");
        assert_eq!(
            render.render_pass(&CancelToken::new()).unwrap(),
            PassStatus::Added { samples: 2 }
        );
        let error = Render::new(&context, &scene, &target, &nodes).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidNode);
    }

    fn base_color(render: &mut Render<'_>) -> Vec<[u32; 4]> {
        while render.render_pass(&CancelToken::new()).unwrap() != PassStatus::Finished {}
        layer(&render.read_image().unwrap(), Channel::BaseColor).to_vec()
    }

    #[test]
    fn gpu_render_uses_the_file_that_it_checked_when_the_file_changes_before_the_first_pass() {
        let directory = tempfile::tempdir().unwrap();
        let nodes = library(&directory, STRIPES);
        let (scene, camera) = textured_square(1.0);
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
        let (scene, camera) = textured_square(1.0);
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
