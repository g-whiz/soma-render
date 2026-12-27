mod gpu {
    use std::cell::Cell;
    use std::f64::consts::PI;
    use std::num::NonZeroU32;

    use crate::ErrorKind;
    use crate::gpu::GpuContext;
    use crate::gpu::kernel::KernelSource;
    use crate::math::{Affine3, Rgb, Vec3, cross, scaled};
    use crate::node::NodeLibrary;
    use crate::render::albedo::SpecularAlbedo;
    use crate::render::lobe_tests::{self, GOLD, LAMBERT, Surface};
    use crate::render::material::grey;
    use crate::render::path::Techniques;
    use crate::render::testing::{
        SkyReference, at, camera, color_modes, context, cube, layer, material, mesh, node,
        render_on, scene, sky_image, spectral,
    };
    use crate::render::{
        CancelToken, Channel, ColorMode, PassStatus, PathTracingSettings, Region, Render,
        RenderTarget, Source, View, Warning, path,
    };
    use crate::scene::{
        Camera, CameraId, Emission, Image, Input, Interpolation, Light, LightShape, Mesh,
        Normalization, Scene, Transform, Value, Visibility,
    };

    const WIDTH: u32 = 256;
    const HEIGHT: u32 = 192;

    const LARGEST_DEVIATION: f64 = 5.0;
    const UPSAMPLING_ERROR: f64 = 2.0e-3;

    const WHITE: Rgb = grey(1.0);
    const LAMP: Rgb = Rgb {
        r: 0.75,
        g: 0.5,
        b: 0.125,
    };

    const TURNED: Affine3 = Affine3 {
        x_axis: [0.36, 0.48, -0.8],
        y_axis: [-0.8, 0.6, 0.0],
        z_axis: [0.48, 0.64, 0.6],
        translation: [0.0; 3],
    };

    #[derive(Clone, Copy)]
    struct Paint {
        surface: Surface,
        emission: Rgb,
    }

    const fn glowing(base: Rgb, emission: Rgb) -> Paint {
        Paint {
            surface: Surface {
                base: [base.r, base.g, base.b],
                ..LAMBERT
            },
            emission,
        }
    }

    const fn matte(base: Rgb) -> Paint {
        glowing(base, grey(0.0))
    }

    const fn paint(surface: Surface) -> Paint {
        Paint {
            surface,
            emission: grey(0.0),
        }
    }

    struct World {
        scene: Scene,
        camera: CameraId,
    }

    #[derive(Clone, Copy)]
    struct Options {
        color: ColorMode,
        max_depth: u32,
        samples: u32,
        seed: u32,
        techniques: Techniques,
    }

    const RGB: Options = Options {
        color: ColorMode::Rgb,
        max_depth: 1,
        samples: 1,
        seed: 0,
        techniques: Techniques::Both,
    };

    fn count(value: u32) -> NonZeroU32 {
        NonZeroU32::new(value).unwrap()
    }

    impl World {
        fn new(
            surfaces: impl IntoIterator<Item = (Mesh, Affine3, Paint)>,
            lights: impl IntoIterator<Item = Light>,
            camera: Camera,
        ) -> Self {
            let (placed, paints): (Vec<_>, Vec<_>) = surfaces
                .into_iter()
                .map(|(mesh, matrix, paint)| ((mesh, matrix), paint))
                .unzip();
            let (mut scene, camera) = scene(&placed, camera);
            let objects: Vec<_> = scene.objects().map(|(id, _)| id).collect();
            let mut edit = scene.edit();
            for (object, Paint { surface, emission }) in objects.into_iter().zip(paints) {
                let color = |color| Input::Value(Value::Color(color));
                let of = |[r, g, b]: [f32; 3]| color(Rgb { r, g, b });
                let number = |number| Input::Value(Value::Float(number));
                let inputs = [
                    ("base_color", of(surface.base)),
                    ("base_metalness", number(surface.metalness)),
                    ("specular_weight", number(surface.weight)),
                    ("specular_color", of(surface.tint)),
                    ("specular_roughness", number(surface.roughness)),
                    ("specular_ior", number(surface.ior)),
                    ("emission_luminance", number(1.0)),
                    ("emission_color", color(emission)),
                ];
                let definition = "ND_open_pbr_surface_surfaceshader";
                let nodes = vec![node("surface", definition, &inputs)];
                let paint = edit.add_material(material("paint", nodes, "out")).unwrap();
                edit.set_object_materials(object, vec![Some(paint)])
                    .unwrap();
            }
            for light in lights {
                edit.add_light(light).unwrap();
            }
            edit.commit().unwrap();
            Self { scene, camera }
        }

        fn target(&self, options: Options) -> RenderTarget {
            let mut target = RenderTarget::new(self.camera);
            target.film.resolution = [WIDTH, HEIGHT].map(count);
            target.kernel = PathTracingSettings {
                color: options.color,
                max_depth: options.max_depth,
            }
            .into();
            target.sampling.samples = count(options.samples);
            target.sampling.seed = options.seed;
            target
        }

        fn trace(&self, context: &GpuContext, options: Options) -> Vec<[f64; 3]> {
            self.trace_with(context, options, &path(options.color))
        }

        fn trace_with(
            &self,
            context: &GpuContext,
            options: Options,
            kernel: &KernelSource,
        ) -> Vec<[f64; 3]> {
            let target = self.target(options);
            let mut render =
                Render::new(context, &self.scene, &target, &NodeLibrary::new()).unwrap();
            match &mut render.accumulation.as_mut().unwrap().source {
                Source::Paths { module, tracer } => {
                    *module = context.load_kernel(kernel, None).unwrap();
                    tracer.techniques = options.techniques;
                }
                Source::View { .. } => panic!("the kernel is the debug kernel"),
            }
            while render.render_pass(&CancelToken::new()).unwrap() != PassStatus::Finished {}
            let colors = render.read_image().unwrap().colors.unwrap();
            assert_eq!(colors.path_tracing.unwrap().color, options.color);
            colors.pixels.iter().map(to_color).collect()
        }
    }

    fn to_color(&[red, green, blue, _]: &[u32; 4]) -> [f64; 3] {
        [red, green, blue].map(|bits| f64::from(f32::from_bits(bits)))
    }

    fn bits(color: [f64; 3]) -> [u64; 3] {
        color.map(f64::to_bits)
    }

    fn light(shape: LightShape, matrix: Affine3, color: Rgb, scale: f32) -> Light {
        Light {
            name: "lamp".into(),
            transform: Transform::new(matrix).unwrap(),
            shape,
            emission: Emission {
                color,
                scale,
                temperature_kelvin: None,
                normalization: Normalization::None,
            },
        }
    }

    fn sky(scale: f32) -> Light {
        let shape = LightShape::Distant {
            angle_degrees: 360.0,
        };
        light(shape, TURNED, WHITE, scale)
    }

    fn dome(image: Option<Image>, matrix: Affine3, color: Rgb) -> Light {
        light(LightShape::Dome { image }, matrix, color, 1.0)
    }

    fn square(size: f32) -> Mesh {
        mesh(
            &[
                [-size, -size, 0.0],
                [size, -size, 0.0],
                [size, size, 0.0],
                [-size, size, 0.0],
            ],
            &[[0, 1, 2], [0, 2, 3]],
        )
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "the points of a mesh are in single precision"
    )]
    fn skewed_box(size: f64) -> Mesh {
        cube(|[x, y, z]| {
            let skewed = [x + 0.3 * y, y - 0.2 * z, z + 0.1 * x];
            [0, 1, 2].map(|row| {
                let axes = [TURNED.x_axis, TURNED.y_axis, TURNED.z_axis];
                let place: f64 = axes
                    .iter()
                    .zip(skewed)
                    .map(|(axis, by)| axis[row] * by)
                    .sum();
                (size * place) as f32
            })
        })
    }

    fn mean_and_error(values: impl ExactSizeIterator<Item = f64> + Clone) -> [f64; 2] {
        let count = f64::from(u32::try_from(values.len()).unwrap());
        let mean = values.clone().sum::<f64>() / count;
        let squares: f64 = values.map(|value| (value - mean).powi(2)).sum();
        [mean, (squares / (count * (count - 1.0))).sqrt()]
    }

    fn assert_mean(name: &str, pixels: &[[f64; 3]], expected: [f64; 3], tolerance: f64) {
        for (axis, expected) in expected.into_iter().enumerate() {
            let [mean, error] = mean_and_error(pixels.iter().map(|pixel| pixel[axis]));
            println!("{name}: {mean} +- {error} for {expected}");
            assert!(
                error < 0.01 * expected,
                "{name}: the image has too much noise"
            );
            assert!(
                (mean - expected).abs() <= LARGEST_DEVIATION * error + tolerance * expected,
                "{name}: {mean} +- {error}, not {expected}"
            );
        }
    }

    fn values(color: Rgb, factor: f64) -> [f64; 3] {
        [color.r, color.g, color.b].map(|value| factor * f64::from(value))
    }

    fn upsampling_error(color: ColorMode) -> f64 {
        match color {
            ColorMode::Rgb => 1.0e-5,
            ColorMode::Spectral { .. } => UPSAMPLING_ERROR,
        }
    }

    fn corner_form_factor(width: f64, height: f64) -> f64 {
        let part = |a: f64, b: f64| {
            let long = (1.0 + a * a).sqrt();
            a / long * (b / long).atan()
        };
        (part(width, height) + part(height, width)) / (2.0 * PI)
    }

    #[test]
    fn gpu_each_technique_alone_gives_the_light_of_the_formula() {
        const RADIANCE: f32 = 8.0;
        const ALBEDO: f32 = 0.5;

        let context = context();
        let narrow = || Camera {
            aperture: [1.0e-4; 2],
            ..camera()
        };
        let slanted = Affine3 {
            x_axis: [0.8, 0.0, -0.6],
            z_axis: [0.6, 0.0, 0.8],
            ..Affine3::IDENTITY
        };
        let half_angle = 20.0_f64.to_radians();
        let lamps = [
            (
                "sphere",
                LightShape::Sphere { radius: 1.25 },
                at([3.0, 0.0, -2.0]),
                1.5625 / 13.0 * 2.0 / 13.0_f64.sqrt(),
            ),
            (
                "rectangle",
                LightShape::Rect {
                    width: 2.0,
                    height: 2.0,
                },
                at([2.0, 1.0, -2.0]),
                corner_form_factor(1.5, 1.0) - corner_form_factor(0.5, 1.0),
            ),
            (
                "distant",
                LightShape::Distant {
                    angle_degrees: 40.0,
                },
                slanted,
                0.8 * half_angle.sin().powi(2),
            ),
        ];
        let (mut together, mut sum) = (Vec::new(), 0.0);
        let mut cases = Vec::new();
        for (name, shape, matrix, form_factor) in lamps {
            let lamp = light(shape, matrix, LAMP, RADIANCE);
            together.push(lamp.clone());
            sum += form_factor;
            cases.push((name, vec![lamp], form_factor));
        }
        cases.push(("all three", together, sum));
        for (name, lights, form_factor) in cases {
            let world = World::new(
                [(square(100.0), at([0.0, 0.0, -4.0]), matte(grey(ALBEDO)))],
                lights,
                narrow(),
            );
            let expected = values(LAMP, f64::from(RADIANCE * ALBEDO) * form_factor);
            for color in color_modes() {
                for (techniques, samples) in [
                    (Techniques::Lights, 2),
                    (Techniques::Surfaces, 16),
                    (Techniques::Both, 2),
                ] {
                    let options = Options {
                        color,
                        samples,
                        techniques,
                        ..RGB
                    };
                    let name = format!("{name}, {color}, {techniques:?}");
                    let pixels = world.trace(&context, options);
                    assert_mean(&name, &pixels, expected, upsampling_error(color));
                }
            }
        }
    }

    #[test]
    fn gpu_light_of_one_direction_needs_no_random_direction() {
        let slanted = Affine3 {
            x_axis: [0.8, 0.0, -0.6],
            z_axis: [0.6, 0.0, 0.8],
            ..Affine3::IDENTITY
        };
        let shape = LightShape::Distant { angle_degrees: 0.0 };
        let base = Rgb {
            r: 0.25,
            g: 0.5,
            b: 1.0,
        };
        let world = World::new(
            [(square(100.0), at([0.0, 0.0, -4.0]), matte(base))],
            [light(shape, slanted, LAMP, 8.0)],
            camera(),
        );
        let factor = 8.0 * 0.8 / PI;
        let expected = [0.75 * 0.25, 0.5 * 0.5, 0.125].map(|value| factor * value);
        for pixel in world.trace(&context(), RGB) {
            for (found, expected) in pixel.into_iter().zip(expected) {
                assert!(
                    (found - expected).abs() < 1.0e-6 * expected,
                    "{found} for {expected}"
                );
            }
        }
    }

    const PLASTIC: Surface = Surface {
        roughness: 0.4,
        ior: 1.8,
        ..lobe_tests::PLASTIC
    };

    const MIXED: Surface = Surface {
        metalness: 0.4,
        weight: 0.7,
        roughness: 0.6,
        ..GOLD
    };

    #[test]
    fn gpu_light_of_one_direction_shows_the_formula_of_each_lobe() {
        let table = SpecularAlbedo::load();
        let context = context();
        let slanted = Affine3 {
            x_axis: [0.8, 0.0, -0.6],
            z_axis: [0.6, 0.0, 0.8],
            ..Affine3::IDENTITY
        };
        let narrow = Camera {
            aperture: [1.0e-6; 2],
            ..camera()
        };
        for surface in [GOLD, PLASTIC, MIXED] {
            for roughness in [0.0, 0.3, 0.7] {
                let surface = Surface {
                    roughness,
                    ..surface
                };
                let lamp = light(
                    LightShape::Distant { angle_degrees: 0.0 },
                    slanted,
                    LAMP,
                    8.0,
                );
                let world = World::new(
                    [(square(100.0), at([0.0, 0.0, -4.0]), paint(surface))],
                    [lamp],
                    narrow.clone(),
                );
                let value = surface.evaluate(&table, [0.0, 0.0, 1.0], [0.6, 0.0, 0.8]);
                let expected = values(LAMP, 8.0);
                let mut largest = 0.0_f64;
                for pixel in world.trace(&context, RGB) {
                    for axis in 0..3 {
                        let expected = expected[axis] * value[axis];
                        largest = largest.max((pixel[axis] - expected).abs() / expected);
                    }
                }
                println!("{surface:?}: largest error {largest:e}");
                assert!(largest < 1.0e-5, "{surface:?}: {largest:e}");
            }
        }
    }

    #[test]
    fn gpu_black_surface_under_a_lamp_stays_black() {
        const DARKEST_SPECTRUM: f64 = 1.0e-6;

        let context = context();
        let sphere = LightShape::Sphere { radius: 1.25 };
        let world = World::new(
            [(square(100.0), at([0.0, 0.0, -4.0]), matte(grey(0.0)))],
            [light(sphere, at([3.0, 0.0, -2.0]), LAMP, 8.0)],
            Camera {
                aperture: [0.1; 2],
                ..camera()
            },
        );
        for color in color_modes() {
            let options = Options {
                color,
                max_depth: 2,
                ..RGB
            };
            let pixels = world.trace(&context, options);
            if color == ColorMode::Rgb {
                assert!(pixels.iter().all(|pixel| bits(*pixel) == [0; 3]));
            }
            let brightest = pixels.as_flattened().iter().copied().fold(0.0, f64::max);
            println!("{color}: at most {brightest:e}");
            assert!(pixels.as_flattened().iter().all(|value| value.is_finite()));
            assert!(brightest < DARKEST_SPECTRUM, "{color}: {brightest}");
        }
    }

    fn corner(paint: Paint) -> Vec<(Mesh, Affine3, Paint)> {
        const PLACE: [f64; 3] = [0.1, -0.05, -2.0];

        let mut corner = Vec::new();
        for (x_axis, y_axis, offset) in [
            ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -0.5]),
            ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-0.5, 0.0, 0.0]),
            ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, -0.5, 0.0]),
            ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.5, 0.0]),
        ] {
            let z_axis = cross(x_axis, y_axis);
            let translation = [0, 1, 2].map(|axis| PLACE[axis] + offset[axis]);
            let matrix = Affine3 {
                x_axis,
                y_axis,
                z_axis,
                translation,
            };
            corner.push((square(0.5), matrix, paint));
        }
        corner
    }

    #[test]
    fn gpu_white_surfaces_disappear_in_a_uniform_sky() {
        let context = context();
        let white = sky_image([5, 3], |_, _| WHITE);
        for (name, light) in [
            ("distant", sky(1.0)),
            ("dome", dome(None, TURNED, WHITE)),
            ("white image", dome(Some(white), TURNED, WHITE)),
        ] {
            let world = World::new(corner(matte(WHITE)), [light], camera());
            for color in color_modes() {
                for techniques in [Techniques::Lights, Techniques::Surfaces, Techniques::Both] {
                    let options = Options {
                        color,
                        max_depth: 24,
                        samples: 2,
                        techniques,
                        ..RGB
                    };
                    let pixels = world.trace(&context, options);
                    let name = format!("{name}, {color}, {techniques:?}");
                    assert_mean(&name, &pixels, [1.0; 3], upsampling_error(color));
                }
            }
        }
    }

    const X: [f64; 3] = [1.0, 0.0, 0.0];
    const Y: [f64; 3] = [0.0, 1.0, 0.0];
    const Z: [f64; 3] = [0.0, 0.0, 1.0];

    fn axes(x_axis: [f64; 3], y_axis: [f64; 3], z_axis: [f64; 3]) -> Affine3 {
        Affine3 {
            x_axis,
            y_axis,
            z_axis,
            translation: [7.0, -5.0, 3.0],
        }
    }

    fn looking(towards: [f64; 3]) -> Camera {
        let back = scaled(towards, -1.0);
        let right = [towards[1], towards[2], towards[0]];
        Camera {
            transform: Transform::new(axes(right, cross(back, right), back)).unwrap(),
            aperture: [0.1; 2],
            ..camera()
        }
    }

    #[test]
    fn gpu_dome_shows_each_side_of_its_image_in_the_right_direction() {
        const COLORS: [[f64; 3]; 6] = [
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, 1.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 1.0, 0.0],
        ];
        let [right, up, front, left, down, back] = [0, 1, 2, 3, 4, 5];

        let image = sky_image([16, 8], |column, row| {
            let side = match (row, column) {
                (0..=1, _) => up,
                (6..=7, _) => down,
                (_, 2..=5) => right,
                (_, 6..=9) => front,
                (_, 10..=13) => left,
                _ => back,
            };
            let [r, g, b] = COLORS[side].map(crate::render::grid::round);
            Rgb { r, g, b }
        });
        let minus = |axis: [f64; 3]| scaled(axis, -1.0);
        let cases = [
            (
                "as it is",
                axes(X, Y, Z),
                [right, up, front, left, down, back],
            ),
            (
                "with the pole along Z",
                axes(X, Z, minus(Y)),
                [right, back, up, left, front, down],
            ),
            (
                "a quarter turn about Y",
                axes(minus(Z), Y, X),
                [front, up, left, back, down, right],
            ),
            (
                "mirrored and larger",
                axes([-3.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, 3.0]),
                [left, up, front, right, down, back],
            ),
        ];
        let context = context();
        for (name, matrix, sides) in cases {
            let directions = [X, Y, Z, minus(X), minus(Y), minus(Z)];
            for (towards, side) in directions.into_iter().zip(sides) {
                let light = || dome(Some(image.clone()), matrix, WHITE);
                let open = World::new([], [light()], looking(towards));
                for pixel in open.trace(&context, RGB) {
                    for (found, expected) in pixel.into_iter().zip(COLORS[side]) {
                        assert!((found - expected).abs() < 1.0e-6, "{name}: {towards:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn gpu_bright_texel_lights_the_side_that_faces_it() {
        let context = context();
        let minus = |axis: [f64; 3]| scaled(axis, -1.0);
        let texels = [[4, 7], [12, 7], [5, 0], [5, 15], [8, 7], [0, 7]];
        let cases = [
            (axes(X, Y, Z), [X, minus(X), Y, minus(Y), Z, minus(Z)]),
            (
                axes(minus(Z), Y, X),
                [minus(Z), Z, Y, minus(Y), X, minus(X)],
            ),
            (
                axes(X, Z, minus(Y)),
                [X, minus(X), Z, minus(Z), minus(Y), Y],
            ),
        ];
        let sides = cases.iter().flat_map(|(matrix, sides)| {
            let sides = texels.into_iter().zip(*sides);
            sides.map(|(texel, towards)| (*matrix, texel, towards))
        });
        for (matrix, texel, towards) in sides {
            let image = sky_image([16, 16], |column, row| {
                grey(if [column, row] == texel { 100.0 } else { 0.0 })
            });
            let world = |side: f64| {
                let camera = looking(scaled(towards, side));
                let away = camera.transform.matrix().translation;
                let back = camera.transform.matrix().z_axis;
                let place = [0, 1, 2].map(|axis| away[axis] - 4.0 * back[axis]);
                let wall = Affine3 {
                    translation: place,
                    ..*camera.transform.matrix()
                };
                let light = dome(Some(image.clone()), matrix, WHITE);
                World::new([(square(9.0), wall, matte(WHITE))], [light], camera)
            };
            for techniques in [Techniques::Lights, Techniques::Surfaces] {
                let options = Options {
                    samples: 4,
                    techniques,
                    ..RGB
                };
                let mean = |side| {
                    let pixels = world(side).trace(&context, options);
                    mean_and_error(pixels.iter().map(|pixel| pixel[0]))[0]
                };
                let [facing, hidden] = [mean(-1.0), mean(1.0)];
                println!("{towards:?}, {techniques:?}: {facing} and {hidden}");
                assert!(facing > 0.1 && hidden < 0.02 * facing);
            }
        }
    }

    fn day(column: usize, row: usize) -> Rgb {
        let height = crate::render::grid::round(f64::from(u32::try_from(row).unwrap()) / 16.0);
        if [column, row] == [20, 5] {
            Rgb {
                r: 900.0,
                g: 800.0,
                b: 600.0,
            }
        } else {
            Rgb {
                r: 0.25 + 0.5 * height,
                g: 0.5,
                b: 1.0 - 0.75 * height,
            }
        }
    }

    #[test]
    fn gpu_each_technique_alone_gives_the_light_of_a_sky_with_a_sun() {
        const ALBEDO: f32 = 0.5;
        let context = context();
        let sky = SkyReference {
            size: [32, 16],
            color: day,
        };
        let narrow = Camera {
            aperture: [1.0e-4; 2],
            ..camera()
        };
        let world = World::new(
            [(square(100.0), at([0.0, 0.0, -4.0]), matte(grey(ALBEDO)))],
            [dome(Some(sky.image()), TURNED, WHITE)],
            narrow,
        );
        let facing = [TURNED.x_axis, TURNED.y_axis, TURNED.z_axis].map(|axis| axis[2]);
        let irradiance = sky.integral(|direction| {
            let cosine: f64 = direction.iter().zip(facing).map(|(a, b)| a * b).sum();
            cosine.max(0.0)
        });
        let expected = irradiance.map(|light| light * f64::from(ALBEDO) / PI);
        for color in color_modes() {
            for (techniques, samples) in [
                (Techniques::Lights, 4),
                (Techniques::Surfaces, 64),
                (Techniques::Both, 4),
            ] {
                let options = Options {
                    color,
                    samples,
                    techniques,
                    ..RGB
                };
                let tolerance = match color {
                    ColorMode::Rgb => 1.0e-4,
                    ColorMode::Spectral { .. } => 0.01,
                };
                let name = format!("{color}, {techniques:?}");
                assert_mean(&name, &world.trace(&context, options), expected, tolerance);
            }
        }
    }

    #[test]
    fn gpu_techniques_agree_on_glossy_and_metal_surfaces_under_a_sun() {
        let context = context();
        let image = sky_image([32, 16], day);
        for (name, surface) in [("plastic", PLASTIC), ("mixed", MIXED), ("gold", GOLD)] {
            let world = World::new(
                [(square(100.0), at([0.0, 0.0, -4.0]), paint(surface))],
                [dome(Some(image.clone()), TURNED, WHITE)],
                camera(),
            );
            let [rgb, _, spectral] = color_modes();
            for color in [rgb, spectral] {
                let traced = |techniques, seed, samples| {
                    let options = Options {
                        color,
                        samples,
                        seed,
                        techniques,
                        ..RGB
                    };
                    world.trace(&context, options)
                };
                let both = traced(Techniques::Both, 0, 32);
                let name = format!("{name}, {color}");
                for (techniques, seed, samples) in
                    [(Techniques::Lights, 1, 48), (Techniques::Surfaces, 2, 192)]
                {
                    let alone = traced(techniques, seed, samples);
                    let name = format!("{name}, {techniques:?}");
                    assert_same_light(&name, &both, &alone, 0.004);
                }
            }
        }
    }

    #[test]
    fn gpu_every_dome_adds_its_light() {
        let context = context();
        let [first, second] = [[4, 2], [6, 5]].map(|size| {
            sky_image(size, |column, row| {
                let [r, g] = [column, row].map(|it| f32::from(u8::try_from(it).unwrap()));
                Rgb { r, g, b: 0.5 }
            })
        });
        let black = sky_image([3, 3], |_, _| grey(0.0));
        let lights = [
            dome(Some(first.clone()), TURNED, WHITE),
            dome(Some(black), TURNED, WHITE),
            dome(Some(second), axes(X, Z, scaled(Y, -1.0)), LAMP),
            dome(None, TURNED, LAMP),
            dome(Some(first), Affine3::IDENTITY, grey(2.0)),
        ];
        let traced = |lights: &[Light]| {
            let world = World::new([], lights.iter().cloned(), camera());
            world.trace(&context, RGB)
        };
        let all = traced(&lights);
        let alone: Vec<_> = lights
            .iter()
            .map(|light| traced(std::slice::from_ref(light)))
            .collect();
        assert!(alone[1].as_flattened().iter().all(|&value| value == 0.0));
        for (index, pixel) in all.iter().enumerate() {
            for axis in [0, 1, 2] {
                let sum: f64 = alone.iter().map(|pixels| pixels[index][axis]).sum();
                assert!((pixel[axis] - sum).abs() < 1.0e-6 * sum, "{pixel:?}");
            }
        }
    }

    #[test]
    fn gpu_render_warns_about_negative_values_in_a_dome() {
        let context = context();
        let warnings = |value: f32| {
            let image = sky_image([2, 2], |_, row| if row == 0 { grey(value) } else { WHITE });
            let twice = [TURNED, Affine3::IDENTITY].map(|it| dome(Some(image.clone()), it, WHITE));
            let world = World::new([], twice, camera());
            let target = world.target(RGB);
            let render = Render::new(&context, &world.scene, &target, &NodeLibrary::new());
            render.unwrap().warnings().to_vec()
        };
        assert_eq!(warnings(-1.0), [Warning::NegativeDomeValues { count: 6 }]);
        assert_eq!(warnings(0.0), []);
    }

    #[test]
    fn gpu_uniform_sky_fills_every_pixel() {
        let context = context();
        let narrow = || Camera {
            transform: Transform::new(TURNED).unwrap(),
            aperture: [1.0e-3; 2],
            ..camera()
        };
        let around = |towards: f64| Affine3 {
            z_axis: scaled(TURNED.z_axis, towards),
            ..TURNED
        };
        let distant = LightShape::Distant {
            angle_degrees: 360.0,
        };
        for shape in [distant, LightShape::Dome { image: None }] {
            for towards in [1.0, -1.0] {
                let sky = light(shape.clone(), around(towards), LAMP, 8.0);
                let world = World::new([], [sky], narrow());
                for pixel in world.trace(&context, RGB) {
                    assert_eq!(pixel, [6.0, 4.0, 1.0], "{shape:?}, {towards}");
                }
            }
        }
    }

    #[test]
    fn gpu_glossy_and_metal_white_surfaces_disappear_in_a_uniform_sky() {
        const INTERPOLATION_ERROR: f64 = 2.0e-3;

        let context = context();
        for metalness in [0.0, 0.5, 1.0] {
            for roughness in [0.0, 0.3, 0.7, 1.0] {
                let white = Surface {
                    metalness,
                    roughness,
                    ..lobe_tests::WHITE
                };
                let world = World::new(corner(paint(white)), [sky(1.0)], camera());
                for color in color_modes() {
                    let options = Options {
                        color,
                        max_depth: 48,
                        samples: 2,
                        ..RGB
                    };
                    let pixels = world.trace(&context, options);
                    let name = format!("metalness {metalness}, {roughness}, {color}");
                    let tolerance = INTERPOLATION_ERROR + upsampling_error(color);
                    assert_mean(&name, &pixels, [1.0; 3], tolerance);
                }
            }
        }
    }

    #[test]
    fn gpu_directions_below_the_surface_carry_no_light() {
        let points = [[-9.0, -9.0], [9.0, -9.0], [9.0, 9.0], [-9.0, 9.0]];
        let tilted = Vec3 {
            x: 0.8,
            y: 0.0,
            z: 0.6,
        };
        let mesh = Mesh::builder(
            points.map(|[x, y]| Vec3 { x, y, z: -1.0 }).to_vec(),
            vec![4],
            vec![0, 1, 2, 3],
        )
        .normals(Interpolation::Constant, vec![tilted])
        .build()
        .unwrap();
        let world = World::new([(mesh, at([0.0; 3]), matte(WHITE))], [sky(1.0)], camera());
        let context = context();
        for techniques in [Techniques::Lights, Techniques::Surfaces, Techniques::Both] {
            let options = Options {
                max_depth: 3,
                samples: 2,
                techniques,
                ..RGB
            };
            let pixels = world.trace(&context, options);
            let name = format!("{techniques:?}");
            assert_mean(&name, &pixels, [0.8; 3], 1.0e-5);
        }
    }

    fn path_with_another_lobe(color: ColorMode) -> KernelSource {
        let kernel = path(color);
        let lobe = include_str!("../gpu/testdata/two_way_lobe.slang");
        let choice = "ISceneBsdf = DefaultBsdf;";
        assert_eq!(kernel.body.matches(choice).count(), 1);
        let body = kernel
            .body
            .replace(choice, "ISurfaceBsdf<SceneColor> = TwoWayLobe<SceneColor>;");
        let body = format!("{lobe}\n{body}");
        KernelSource {
            body: body.leak(),
            ..kernel
        }
    }

    #[test]
    fn gpu_wavelengths_with_other_densities_and_directions_give_the_right_colour() {
        let context = context();
        let ground = || (square(100.0), at([0.0, 0.0, -4.0]), matte(LAMP));
        let lamp = light(
            LightShape::Sphere { radius: 1.25 },
            at([3.0, 0.0, -2.0]),
            LAMP,
            8.0,
        );
        let form_factor = 1.5625 / 13.0 * 2.0 / 13.0_f64.sqrt();
        let narrow = Camera {
            aperture: [1.0e-4; 2],
            ..camera()
        };
        let under_lamp = World::new([ground()], [lamp], narrow);
        let under_sky = World::new(corner(matte(LAMP)), [sky(1.0)], camera());
        for wavelengths in [4, 5] {
            for techniques in [Techniques::Lights, Techniques::Surfaces, Techniques::Both] {
                let options = Options {
                    color: spectral(wavelengths),
                    samples: 32,
                    techniques,
                    ..RGB
                };
                let name = format!("{wavelengths} wavelengths, {techniques:?}");
                let trace = |world: &World, options| {
                    world.trace_with(&context, options, &path_with_another_lobe(options.color))
                };
                let pixels = trace(&under_lamp, options);
                let expected = values(LAMP, 8.0 * 0.5 * form_factor);
                assert_mean(
                    &format!("lamp, {name}"),
                    &pixels,
                    expected,
                    UPSAMPLING_ERROR,
                );
                if techniques == Techniques::Lights {
                    continue;
                }
                let options = Options {
                    max_depth: 24,
                    samples: 8,
                    ..options
                };
                let pixels = trace(&under_sky, options);
                assert_mean(&format!("sky, {name}"), &pixels, [1.0; 3], UPSAMPLING_ERROR);
            }
        }
    }

    #[test]
    fn gpu_counts_of_the_samples_do_not_change_the_image() {
        let context = context();
        let world = small_world();
        let mut target = world.target(Options { samples: 4, ..RGB });
        let plain = render_on(&context, &world.scene, &target);
        target.aovs = vec![Channel::Samples, Channel::Invalid];
        let measured = render_on(&context, &world.scene, &target);
        assert!(plain.colors == measured.colors);
    }

    #[test]
    fn gpu_variance_is_infinite_when_the_samples_are_too_far_apart() {
        let context = context();
        let world = World::new(
            [(skewed_box(1.0), at([0.0, 0.0, -3.0]), matte(LAMP))],
            [sky(1.0e25)],
            camera(),
        );
        let mut target = world.target(Options { samples: 4, ..RGB });
        target.aovs = vec![Channel::Variance];
        let nodes = NodeLibrary::new();
        let mut render = Render::new(&context, &world.scene, &target, &nodes).unwrap();
        let mut passes = Vec::new();
        while let PassStatus::Added { .. } = render.render_pass(&CancelToken::new()).unwrap() {
            passes.push(render.read_pass().unwrap());
        }
        let image = render.read_image().unwrap();
        let mut varied = 0;
        for (index, variance) in layer(&image, Channel::Variance).iter().enumerate() {
            let variance = f32::from_bits(variance[0]);
            let bits = |pass: &Vec<[f32; 4]>| pass[index].map(f32::to_bits);
            if passes.iter().all(|pass| bits(pass) == bits(&passes[0])) {
                assert!(!variance.is_nan(), "pixel {index}");
            } else {
                varied += 1;
                assert!(variance.is_infinite() && variance > 0.0, "{variance}");
            }
        }
        assert!(varied > 100, "{varied}");
        assert_eq!(render.warnings(), []);
    }

    #[test]
    fn gpu_render_warns_about_a_scene_without_light() {
        let context = context();
        let dark = || (square(1.0), at([0.0, 0.0, -4.0]), matte(LAMP));
        let lamp = || {
            let paint = glowing(LAMP, grey(0.5));
            (square(1.0), at([0.0, 0.0, 4.0]), paint)
        };
        let nodes = NodeLibrary::new();
        let warnings = |world: &World, target: &RenderTarget| {
            let render = Render::new(&context, &world.scene, target, &nodes).unwrap();
            render.warnings().to_vec()
        };
        let mut unlit = World::new([dark()], [], camera());
        let mut target = unlit.target(RGB);
        assert_eq!(warnings(&unlit, &target), [Warning::NoLight]);
        target.kernel = View::default().into();
        assert_eq!(warnings(&unlit, &target), []);
        let lit = World::new([dark()], [sky(1.0)], camera());
        assert_eq!(warnings(&lit, &lit.target(RGB)), []);

        unlit = World::new([dark(), lamp()], [], camera());
        assert_eq!(warnings(&unlit, &unlit.target(RGB)), []);
        let hidden = unlit.scene.instances().nth(1).unwrap().0;
        let mut edit = unlit.scene.edit();
        edit.set_instance_visibility(hidden, Visibility::Hidden)
            .unwrap();
        edit.commit().unwrap();
        assert_eq!(warnings(&unlit, &unlit.target(RGB)), [Warning::NoLight]);
    }

    #[test]
    fn gpu_channels_describe_the_samples_of_each_pixel() {
        let context = context();
        let world = small_world();
        let mut target = world.target(Options { samples: 9, ..RGB });
        target.aovs = vec![Channel::Variance, Channel::Samples, Channel::Invalid];
        let nodes = NodeLibrary::new();
        let mut render = Render::new(&context, &world.scene, &target, &nodes).unwrap();
        let mut passes: Vec<Vec<f64>> = Vec::new();
        while render.render_pass(&CancelToken::new()).unwrap() != PassStatus::Finished {
            let pass = render.read_pass().unwrap();
            let luminance = |&[red, green, blue, is_valid]: &[f32; 4]| {
                assert_eq!(is_valid.to_bits(), 1.0_f32.to_bits());
                0.2126 * f64::from(red) + 0.7152 * f64::from(green) + 0.0722 * f64::from(blue)
            };
            passes.push(pass.iter().map(luminance).collect());
            let count = passes.len();
            if ![1, 2, 4, 9].contains(&count) {
                continue;
            }
            let image = render.read_image().unwrap();
            let expected = u32::try_from(count).unwrap();
            let is = |channel, value| layer(&image, channel).iter().all(|pixel| pixel[0] == value);
            assert!(is(Channel::Samples, expected) && is(Channel::Invalid, 0));
            let mut largest = 0.0_f64;
            for (index, found) in layer(&image, Channel::Variance).iter().enumerate() {
                let found = f64::from(f32::from_bits(found[0]));
                if count == 1 {
                    assert!(found.is_infinite() && found > 0.0);
                    continue;
                }
                let count = f64::from(expected);
                let used = passes.len().min(4);
                let sequences: Vec<_> = (0..used)
                    .map(|sequence| {
                        let samples = passes.iter().skip(sequence).step_by(4);
                        let share = f64::from(u32::try_from(samples.len()).unwrap()) / count;
                        let sum: f64 = samples.map(|pass| pass[index]).sum();
                        [share, sum / count / share]
                    })
                    .collect();
                let mean: f64 = sequences.iter().map(|[share, mean]| share * mean).sum();
                let squares = sequences
                    .iter()
                    .map(|[share, of_sequence]| share * (of_sequence - mean).powi(2));
                let variance = squares.sum::<f64>() / f64::from(expected.min(4) - 1);
                largest = largest.max(variance);
                let brightest = passes.iter().map(|pass| pass[index]).fold(0.0, f64::max);
                let rounding = brightest * 4.0 * 0.5_f64.powi(24);
                let tolerance = 2.0 * rounding * variance.sqrt() + rounding * rounding;
                assert!(
                    (found - variance).abs() <= tolerance + 1.0e-6 * variance,
                    "pixel {index}: {found} for {variance}"
                );
            }
            assert!(count == 1 || largest > 1.0e-4, "every sample is equal");
        }
        assert_eq!(render.warnings(), []);
    }

    #[test]
    fn gpu_cancelled_pass_changes_nothing_and_is_rendered_again() {
        const DEPTH: usize = 2;
        const DISPATCHES: usize = 4 * DEPTH + 4;

        let context = context();
        let world = small_world();
        let mut target = world.target(Options {
            samples: 3,
            max_depth: DEPTH.try_into().unwrap(),
            ..RGB
        });
        target.aovs = vec![Channel::Depth, Channel::Variance];
        let nodes = NodeLibrary::new();
        let new = || Render::new(&context, &world.scene, &target, &nodes).unwrap();
        let token = CancelToken::new();
        let mut straight = new();
        let mut interrupted = new();
        for samples in 1..=3 {
            let before = interrupted.read_image().ok();
            let last = interrupted.read_pass().ok();
            assert_eq!(before.is_some(), samples > 1);
            let dispatches = DISPATCHES + usize::from(samples == 1);
            for allowed in 0..dispatches {
                let seen = Cell::new(0);
                let is_cancelled = || {
                    seen.set(seen.get() + 1);
                    seen.get() > allowed
                };
                let status = interrupted.render_pass_unless(&is_cancelled).unwrap();
                assert_eq!(status, PassStatus::Cancelled, "after {allowed} dispatches");
                assert!(interrupted.read_image().ok() == before, "{allowed}");
                assert!(interrupted.read_pass().ok() == last, "{allowed}");
            }
            let expected = straight.render_pass(&token).unwrap();
            assert_eq!(expected, PassStatus::Added { samples });
            assert_eq!(interrupted.render_pass(&token).unwrap(), expected);
            assert_eq!(interrupted.read_pass().ok(), straight.read_pass().ok());
        }
        assert_eq!(interrupted.read_image().ok(), straight.read_image().ok());
        token.cancel();
        assert_eq!(new().render_pass(&token).unwrap(), PassStatus::Cancelled);
    }

    #[test]
    fn gpu_closed_box_sums_the_light_of_every_depth() {
        const EMISSION: Rgb = Rgb {
            r: 2.0,
            g: 1.0,
            b: 0.5,
        };

        let context = context();
        let paint = glowing(grey(0.5), EMISSION);
        let world = World::new([(skewed_box(3.0), Affine3::IDENTITY, paint)], [], camera());
        for color in color_modes() {
            for max_depth in [0, 1, 2, 3, 4, 9] {
                let series = 2.0 - 0.5_f64.powi(i32::try_from(max_depth).unwrap());
                let expected = values(EMISSION, series);
                let is_exact = color == ColorMode::Rgb && max_depth <= 3;
                let options = Options {
                    color,
                    max_depth,
                    samples: if is_exact { 1 } else { 2 },
                    ..RGB
                };
                let pixels = world.trace(&context, options);
                if is_exact {
                    for (found, expected) in pixels
                        .iter()
                        .flat_map(|pixel| pixel.iter().copied().zip(expected))
                    {
                        let error = (found - expected).abs();
                        assert!(error <= 1.0e-6 * expected, "{max_depth}: {found}");
                    }
                }
                let name = format!("{color}, depth {max_depth}");
                assert_mean(&name, &pixels, expected, upsampling_error(color));
            }
        }
    }

    #[test]
    fn gpu_no_light_enters_a_closed_box() {
        let context = context();
        for size in [1.0, 37.7, 1234.5] {
            let stretched = Affine3 {
                x_axis: TURNED.x_axis.map(|value| 0.01 * value),
                y_axis: TURNED.y_axis.map(|value| 0.01 * value),
                z_axis: TURNED.z_axis.map(|value| 0.01 * value),
                translation: [0.0; 3],
            };
            for (points, matrix) in [(size, Affine3::IDENTITY), (100.0 * size, stretched)] {
                let world = World::new(
                    [(skewed_box(points), matrix, matte(WHITE))],
                    [sky(1.0)],
                    camera(),
                );
                let options = Options {
                    max_depth: 24,
                    samples: 2,
                    ..RGB
                };
                let pixels = world.trace(&context, options);
                let is_black = |pixel: &&[f64; 3]| pixel.iter().all(|value| value.to_bits() == 0);
                let lit = pixels.len() - pixels.iter().filter(is_black).count();
                assert_eq!(lit, 0, "pixels with light in the box of size {size}");
            }
        }
    }

    fn assert_same_light(name: &str, both: &[[f64; 3]], alone: &[[f64; 3]], most_noise: f64) {
        for axis in 0..3 {
            let [mean, _] = mean_and_error(both.iter().map(|pixel| pixel[axis]));
            let differences = both.iter().zip(alone);
            let [difference, error] =
                mean_and_error(differences.map(|(both, alone)| both[axis] - alone[axis]));
            println!("{name}: {mean}, {difference} +- {error}");
            assert!(error < most_noise * mean, "{name}: too much noise");
            assert!(
                difference.abs() < LARGEST_DEVIATION * error,
                "{name}: {difference} +- {error} of {mean}"
            );
        }
    }

    fn assert_techniques_agree(name: &str, walls: Paint, block: Paint, samples: u32) {
        let context = context();
        let facing_down = Affine3 {
            y_axis: [0.0, 0.0, -1.0],
            z_axis: [0.0, 1.0, 0.0],
            ..at([0.0, 0.9, -2.5])
        };
        let shape = LightShape::Rect {
            width: 0.8,
            height: 0.8,
        };
        let world = World::new(
            [
                (skewed_box(8.0), Affine3::IDENTITY, walls),
                (skewed_box(0.8), at([0.2, -0.3, -2.5]), block),
            ],
            [light(shape, facing_down, LAMP, 8.0)],
            camera(),
        );
        let [rgb, _, spectral] = color_modes();
        for color in [rgb, spectral] {
            let trace = |techniques, seed, samples| {
                let options = Options {
                    color,
                    max_depth: 5,
                    samples,
                    techniques,
                    seed,
                };
                world.trace(&context, options)
            };
            let both = trace(Techniques::Both, 0, samples);
            for (techniques, seed, samples) in [
                (Techniques::Lights, 1, samples),
                (Techniques::Surfaces, 2, 2 * samples),
            ] {
                let alone = trace(techniques, seed, samples);
                let name = format!("{name}, {color}, {techniques:?}");
                assert_same_light(&name, &both, &alone, 0.01);
            }
        }
    }

    #[test]
    fn gpu_techniques_agree_where_light_bounces_between_coloured_walls() {
        let red = Rgb {
            r: 0.7,
            g: 0.15,
            b: 0.1,
        };
        assert_techniques_agree("matte", matte(grey(0.6)), matte(red), 8);
    }

    #[test]
    fn gpu_techniques_agree_on_glossy_and_metal_surfaces() {
        for (name, walls, block) in [("metal", PLASTIC, GOLD), ("mixed", MIXED, PLASTIC)] {
            assert_techniques_agree(name, paint(walls), paint(block), 16);
        }
    }

    #[test]
    fn gpu_camera_sees_a_light_only_in_front_of_the_surfaces() {
        let context = context();
        let sphere = || LightShape::Sphere { radius: 3.0 };
        let far = || light(sphere(), at([0.0, 0.0, -10.0]), LAMP, 8.0);
        let seen = |surface: Option<f64>, lamp: Light, far_clip: f32| {
            let surfaces =
                surface.map(|depth| (square(100.0), at([0.0, 0.0, -depth]), matte(WHITE)));
            let camera = Camera {
                aperture: [0.1; 2],
                clipping_range: [0.5, far_clip],
                ..camera()
            };
            let options = Options {
                max_depth: 0,
                ..RGB
            };
            let pixels = World::new(surfaces, [lamp], camera).trace(&context, options);
            assert!(pixels.iter().all(|pixel| bits(*pixel) == bits(pixels[0])));
            pixels[0]
        };
        let lit = values(LAMP, 8.0);
        assert_eq!(seen(None, far(), 100.0), lit);
        assert_eq!(seen(Some(8.0), far(), 100.0), lit);
        assert_eq!(seen(Some(4.0), far(), 100.0), [0.0; 3]);
        assert_eq!(seen(None, far(), 5.0), [0.0; 3]);
        assert_eq!(seen(None, sky(2.0), 5.0), [2.0; 3]);
        assert_eq!(seen(Some(4.0), sky(2.0), 5.0), [0.0; 3]);
        assert_eq!(seen(Some(8.0), sky(2.0), 5.0), [2.0; 3]);
    }

    fn small_world() -> World {
        World::new(
            [
                (square(100.0), at([0.0, 0.0, -4.0]), matte(grey(0.5))),
                (skewed_box(1.0), at([0.0, 0.0, -3.0]), matte(LAMP)),
            ],
            [sky(1.0)],
            camera(),
        )
    }

    fn luminance([red, green, blue]: [f64; 3]) -> f64 {
        0.2126 * red + 0.7152 * green + 0.0722 * blue
    }

    fn many_lights() -> World {
        let sphere = LightShape::Sphere { radius: 0.5 };
        let rectangle = LightShape::Rect {
            width: 1.0,
            height: 2.0,
        };
        World::new(
            [
                (square(100.0), at([0.0, 0.0, -4.0]), matte(grey(0.5))),
                (skewed_box(1.0), at([0.0, 0.0, -3.0]), matte(LAMP)),
            ],
            [
                sky(0.25),
                light(sphere, at([1.5, 0.0, -3.0]), WHITE, 4.0),
                light(rectangle, at([-1.0, 0.5, -2.0]), LAMP, 2.0),
            ],
            camera(),
        )
    }

    #[test]
    fn gpu_rgb_samples_have_less_noise_than_independent_ones_and_the_same_mean() {
        check_against_independent_samples(ColorMode::Rgb);
    }

    #[test]
    fn gpu_spectral_samples_have_less_noise_than_independent_ones_and_the_same_mean() {
        check_against_independent_samples(spectral(4));
    }

    fn check_against_independent_samples(color: ColorMode) {
        const SIDE: u32 = 96;
        const BLOCK: u32 = 24;
        const SAMPLES: u32 = 16;
        const IMAGES: [u32; 4] = [0, 1, 2, 3];
        const LEAST_GAIN: f64 = 2.0;

        let context = context();
        let world = many_lights();
        let mut target = world.target(Options {
            color,
            max_depth: 3,
            samples: SAMPLES,
            ..RGB
        });
        target.film.resolution = [SIDE; 2].map(count);
        let render = |seed_of: &dyn Fn(u32) -> u32| -> Vec<f64> {
            let nodes = NodeLibrary::new();
            let mut render = Render::new(&context, &world.scene, &target, &nodes).unwrap();
            for pass in 0..SAMPLES {
                render.accumulation.as_mut().unwrap().sampling.seed = seed_of(pass);
                render.render_pass(&CancelToken::new()).unwrap();
            }
            let colors = render.read_image().unwrap().colors.unwrap();
            let pixels = colors.pixels.iter();
            pixels.map(|pixel| luminance(to_color(pixel))).collect()
        };
        let moments = |images: [Vec<f64>; IMAGES.len()]| -> Vec<[f64; 2]> {
            (0..images[0].len())
                .map(|pixel| {
                    let [mean, error] = mean_and_error(images.iter().map(|it| it[pixel]));
                    [mean, error * error]
                })
                .collect()
        };
        let even = moments(IMAGES.map(|image| render(&|_| image)));
        let independent =
            moments(IMAGES.map(|image| render(&|pass| 1000 + SAMPLES * image + pass)));

        let noise = |moments: &[[f64; 2]]| moments.iter().map(|it| it[1]).sum::<f64>();
        let gain = noise(&independent) / noise(&even);
        println!("independent samples have {gain:.2} times the variance");
        assert!(gain > LEAST_GAIN, "{gain}");

        let blocks = SIDE / BLOCK;
        let mut differences = vec![[0.0; 3]; usize::try_from(blocks * blocks).unwrap()];
        let places = (0..SIDE).flat_map(|row| (0..SIDE).map(move |column| [column, row]));
        for (([column, row], one), other) in places.zip(&even).zip(&independent) {
            let block = row / BLOCK * blocks + column / BLOCK;
            let [difference, variance, sum] = &mut differences[usize::try_from(block).unwrap()];
            *difference += one[0] - other[0];
            *variance += one[1] + other[1];
            *sum += other[0];
        }
        for (block, [difference, variance, sum]) in differences.into_iter().enumerate() {
            let error = variance.sqrt();
            println!(
                "block {block}: {:.2e} +- {:.2e} of the mean",
                difference / sum,
                error / sum
            );
            assert!(
                difference.abs() < LARGEST_DEVIATION * error,
                "block {block}"
            );
        }
    }

    #[test]
    fn gpu_variance_in_rgb_is_that_of_images_with_other_seeds() {
        check_variance_over_seeds(ColorMode::Rgb);
    }

    #[test]
    fn gpu_variance_in_spectral_colour_is_that_of_images_with_other_seeds() {
        check_variance_over_seeds(spectral(4));
    }

    fn check_variance_over_seeds(color: ColorMode) {
        const SIDE: u32 = 96;
        const IMAGES: [u32; 8] = [0, 1, 2, 3, 4, 5, 6, 7];
        const LARGEST_ERROR: f64 = 0.04;

        let context = context();
        let world = many_lights();
        let nodes = NodeLibrary::new();
        let images = IMAGES.map(|seed| {
            let mut target = world.target(Options {
                color,
                max_depth: 3,
                samples: 16,
                seed,
                ..RGB
            });
            target.film.resolution = [SIDE; 2].map(count);
            target.aovs = vec![Channel::Variance];
            let mut render = Render::new(&context, &world.scene, &target, &nodes).unwrap();
            while render.render_pass(&CancelToken::new()).unwrap() != PassStatus::Finished {}
            let image = render.read_image().unwrap();
            let estimates = layer(&image, Channel::Variance).iter();
            let estimates: Vec<_> = estimates
                .map(|pixel| f64::from(f32::from_bits(pixel[0])))
                .collect();
            let pixels = image.colors.unwrap().pixels;
            let brightness: Vec<_> = pixels.iter().map(|it| luminance(to_color(it))).collect();
            (brightness, estimates)
        });
        let count = f64::from(u32::try_from(IMAGES.len()).unwrap());
        let pixels = 0..images[0].0.len();
        let pairs = pixels.map(|pixel| {
            let [_, error] = mean_and_error(images.iter().map(|it| it.0[pixel]));
            let estimate: f64 = images.iter().map(|it| it.1[pixel]).sum();
            [estimate / count, count * error * error]
        });
        let pairs: Vec<_> = pairs.collect();
        let [found, _] = mean_and_error(pairs.iter().map(|it| it[0]));
        let [actual, _] = mean_and_error(pairs.iter().map(|it| it[1]));
        let [difference, error] = mean_and_error(pairs.iter().map(|it| it[0] - it[1]));
        println!("the channel says {found:e} for {actual:e}, {difference:e} +- {error:e} apart");
        assert!(
            error < LARGEST_ERROR * actual,
            "the test has too much noise"
        );
        assert!(difference.abs() < LARGEST_DEVIATION * error);
    }

    #[test]
    fn gpu_seed_repeats_the_image_and_another_seed_changes_it() {
        let context = context();
        let world = small_world();
        let traced = |seed| world.trace(&context, Options { seed, ..RGB });
        let first = traced(1);
        assert_eq!(first, traced(1));
        assert_ne!(first, traced(2));
    }

    #[test]
    fn gpu_lights_move_with_the_camera_and_the_surfaces() {
        let context = context();
        let traced = |offset: [f64; 3]| {
            let moved = |matrix: Affine3| Affine3 {
                translation: [0, 1, 2].map(|axis| matrix.translation[axis] + offset[axis]),
                ..matrix
            };
            let sphere = LightShape::Sphere { radius: 0.5 };
            let rectangle = LightShape::Rect {
                width: 1.0,
                height: 2.0,
            };
            let world = World::new(
                [(square(100.0), moved(at([0.0, 0.0, -4.0])), matte(LAMP))],
                [
                    light(sphere, moved(at([1.0, 0.0, -3.0])), WHITE, 4.0),
                    light(rectangle, moved(at([-1.0, 0.5, -2.0])), LAMP, 2.0),
                ],
                Camera {
                    transform: Transform::new(moved(Affine3::IDENTITY)).unwrap(),
                    ..camera()
                },
            );
            world.trace(&context, RGB)
        };
        let pixels = traced([0.0; 3]);
        assert!(pixels.iter().filter(|it| it[0] > 0.0).count() > 1000);
        assert_eq!(pixels, traced([1024.0, -512.0, 256.0]));
    }

    #[test]
    fn gpu_only_the_path_tracer_needs_supported_lights() {
        let context = context();
        let stretched = Affine3 {
            y_axis: [0.0, 2.0, 0.0],
            ..Affine3::IDENTITY
        };
        let egg = light(LightShape::Sphere { radius: 1.0 }, stretched, WHITE, 1.0);
        let world = World::new([], [egg], camera());
        let mut target = world.target(RGB);
        let nodes = NodeLibrary::new();
        let error = Render::new(&context, &world.scene, &target, &nodes).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::UnsupportedLight);
        for view in [View::default(), View::Channel(Channel::Depth)] {
            target.kernel = view.into();
            Render::new(&context, &world.scene, &target, &nodes).unwrap();
        }
    }

    #[test]
    fn gpu_region_has_the_pixels_of_the_whole_image() {
        let context = context();
        let world = small_world();
        let options = Options {
            color: ColorMode::default(),
            max_depth: 4,
            samples: 2,
            ..RGB
        };
        let whole = world.trace(&context, options);
        let mut target = world.target(options);
        let (offset, size) = ([121, 70], [19, 13]);
        target.film.region = Some(Region {
            offset,
            size: size.map(count),
        });
        let image = render_on(&context, &world.scene, &target);
        let part = image.colors.unwrap().pixels;
        assert_eq!(part.len(), 19 * 13);
        let coordinates =
            (0..size[1]).flat_map(|row| (0..size[0]).map(move |column| (row, column)));
        for (pixel, (row, column)) in part.iter().zip(coordinates) {
            let index = (row + offset[1]) * WIDTH + column + offset[0];
            let expected = whole[usize::try_from(index).unwrap()];
            assert_eq!(to_color(pixel), expected, "{column},{row}");
        }
    }

    #[test]
    fn gpu_channels_beside_the_path_tracer_are_those_of_the_debug_kernel() {
        let context = context();
        let world = small_world();
        let mut target = world.target(RGB);
        target.aovs = vec![Channel::Depth, Channel::BaseColor];
        let traced = render_on(&context, &world.scene, &target);
        assert!(traced.colors.is_some());
        target.kernel = View::Channel(Channel::Depth).into();
        let shown = render_on(&context, &world.scene, &target);
        for channel in [Channel::Depth, Channel::BaseColor] {
            assert_eq!(layer(&traced, channel), layer(&shown, channel));
        }
    }

    #[test]
    fn gpu_path_tracer_rejects_what_would_create_light_and_too_many_depths() {
        let context = context();
        let bright = Rgb { g: 1.25, ..WHITE };
        let world = World::new(
            [(square(1.0), at([0.0, 0.0, -4.0]), matte(bright))],
            [],
            camera(),
        );
        let mut target = world.target(RGB);
        let new = |target: &RenderTarget| {
            Render::new(&context, &world.scene, target, &NodeLibrary::new()).map(|_| ())
        };
        let error = new(&target).unwrap_err();
        assert!(error.to_string().contains("base_color"), "{error}");

        target.kernel = PathTracingSettings {
            max_depth: 1025,
            ..PathTracingSettings::default()
        }
        .into();
        assert_eq!(
            new(&target).unwrap_err().kind(),
            ErrorKind::InvalidRenderTarget
        );

        target.kernel = View::Channel(Channel::BaseColor).into();
        new(&target).unwrap();
    }
}
