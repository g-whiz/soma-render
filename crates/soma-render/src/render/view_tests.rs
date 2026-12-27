mod gpu {
    use std::num::NonZeroU32;

    use crate::ErrorKind;
    use crate::gpu::GpuContext;
    use crate::math::{Affine3, Vec3, dot, unit};
    use crate::node::NodeLibrary;
    use crate::output::RenderedImage;
    use crate::render::channel_tests::gpu::{
        Placed, camera_away_from_the_origin, expected_values, scene_with_gaps_in_the_identifiers,
    };
    use crate::render::ray_caster::{
        Expected, HEIGHT, Surface, WIDTH, cast_through, length, minus, pixel_centre,
    };
    use crate::render::testing::{
        at, camera, context, layer, material, mesh, node, render_on, scene,
    };
    use crate::render::{
        CancelToken, Channel, IDENTIFIER_COLORS, MaterialOverride, PassStatus, Region, Render,
        RenderTarget, SolidColoring, View, WireframeBackground,
    };
    use crate::scene::{Camera, CameraId, Interpolation, Mesh, Scene, Transform};

    const LIGHTS: [([f64; 3], f64); 3] = [
        ([-1.0, 1.5, 2.0], 0.7),
        ([1.5, 0.2, 1.5], 0.3),
        ([0.0, -1.0, 1.0], 0.2),
    ];
    const SOLID_TOLERANCE: f64 = 6.0e-5;
    const LINE_MARGIN: f64 = 1.0e-2;
    const WIDTH_TOLERANCE: f64 = 0.08;
    const CEILING_TOLERANCE: f64 = 9.0e-3;
    const WALL_TOLERANCE: f64 = 0.014;
    const LIGHT_TOLERANCE: f64 = 1.0e-6;
    const SUM_TOLERANCE: f64 = 1.0e-6;

    const ALL_VIEWS: [View; 7] = [
        View::Solid {
            coloring: SolidColoring::Material,
        },
        View::Solid {
            coloring: SolidColoring::Object,
        },
        View::Solid {
            coloring: SolidColoring::Random,
        },
        View::Solid {
            coloring: SolidColoring::Texture,
        },
        View::Wireframe {
            background: WireframeBackground::None,
        },
        View::Wireframe {
            background: WireframeBackground::Solid(SolidColoring::Object),
        },
        View::Occlusion { distance: None },
    ];

    fn count(samples: u32) -> NonZeroU32 {
        NonZeroU32::new(samples).unwrap()
    }

    fn target(camera: CameraId, view: View, samples: u32) -> RenderTarget {
        let mut target = RenderTarget::new(camera);
        target.film.resolution = [WIDTH, HEIGHT].map(count);
        target.kernel = view.into();
        target.sampling.samples = count(samples);
        target
    }

    fn colors(image: &RenderedImage) -> Vec<[f64; 3]> {
        let colors = image.colors.as_ref().unwrap().pixels.iter();
        colors
            .map(|&[r, g, b, _]| [r, g, b].map(|bits| f64::from(f32::from_bits(bits))))
            .collect()
    }

    fn is_grey(color: &[f64; 3]) -> bool {
        let [red, green, blue] = color.map(f64::to_bits);
        red == green && green == blue
    }

    fn mean(values: impl ExactSizeIterator<Item = f64>) -> f64 {
        let count = f64::from(u32::try_from(values.len()).unwrap());
        values.sum::<f64>() / count
    }

    fn pixels() -> impl Iterator<Item = [u32; 2]> {
        (0..HEIGHT).flat_map(|row| (0..WIDTH).map(move |column| [column, row]))
    }

    fn film_position([column, row]: [u32; 2], sample: u32, seed: u32) -> [f64; 2] {
        let mut v = [row * WIDTH + column, sample, 0, seed]
            .map(|it| it.wrapping_mul(1_664_525).wrapping_add(1_013_904_223));
        let mix = |v: &mut [u32; 4]| {
            for (to, a, b) in [(0, 1, 3), (1, 2, 0), (2, 0, 1), (3, 1, 2)] {
                v[to] = v[to].wrapping_add(v[a].wrapping_mul(v[b]));
            }
        };
        mix(&mut v);
        v = v.map(|it| it ^ (it >> 16));
        mix(&mut v);
        let fraction = |bits: u32| f64::from(bits / 256) / 16_777_216.0;
        [
            f64::from(column) + fraction(v[0]),
            f64::from(row) + fraction(v[1]),
        ]
    }

    fn light_on(normal: [f64; 3], camera: &Camera) -> f64 {
        let received = LIGHTS.map(|(direction, strength)| {
            let towards = camera.transform.matrix().apply_linear(direction);
            (strength * dot(unit(towards), normal)).max(0.0)
        });
        received.iter().sum()
    }

    fn color_of(identifier: u32) -> [f64; 3] {
        IDENTIFIER_COLORS.color(identifier).unwrap_or([0.8; 3])
    }

    fn turned_camera() -> Camera {
        let [x, y, z] = [
            [0.8, 0.6, 0.0],
            [-0.6 * 0.995, 0.8 * 0.995, 0.099_874_921_777_190_89],
            [
                0.6 * 0.099_874_921_777_190_89,
                -0.8 * 0.099_874_921_777_190_89,
                0.995,
            ],
        ];
        let camera = camera_away_from_the_origin();
        let translation = camera.transform.matrix().translation;
        Camera {
            transform: Transform::new(Affine3 {
                x_axis: x.map(|component| 2.0 * component),
                y_axis: y.map(|component| 2.0 * component),
                z_axis: z.map(|component| 2.0 * component),
                translation,
            })
            .unwrap(),
            ..camera
        }
    }

    fn surfaces(placed: &[Placed]) -> Vec<(Mesh, Affine3)> {
        let surfaces = placed.iter().map(|it| (it.mesh.clone(), it.matrix));
        surfaces.collect()
    }

    fn expected_mean(
        placed: &[(Mesh, Affine3)],
        camera: &Camera,
        pixel: [u32; 2],
        samples: u32,
        value: impl Fn(&Surface, [f64; 2]) -> Option<[f64; 3]>,
    ) -> Option<[f64; 3]> {
        let mut sum = [0.0; 3];
        for sample in 0..samples {
            let position = film_position(pixel, sample, 5);
            let value = match cast_through(placed, camera, position) {
                Expected::Uncertain => return None,
                Expected::Nothing => [0.0; 3],
                Expected::Surface(surface) => value(&surface, position)?,
            };
            sum = [0, 1, 2].map(|axis| sum[axis] + value[axis] / f64::from(samples));
        }
        Some(sum)
    }

    fn compare(
        image: &RenderedImage,
        tolerance: f64,
        expected: impl Fn([u32; 2]) -> Option<[f64; 3]>,
    ) {
        let [mut lit, mut skipped, mut largest] = [0.0_f64; 3];
        for (pixel, found) in pixels().zip(colors(image)) {
            let Some(expected) = expected(pixel) else {
                skipped += 1.0;
                continue;
            };
            let error = length(minus(found, expected));
            assert!(error <= tolerance, "{pixel:?}: {found:?}, not {expected:?}");
            largest = largest.max(error);
            lit += f64::from(u8::from(length(expected) > 0.0));
        }
        println!("{lit} lit pixels, {skipped} skipped, largest error {largest:e}");
        assert!(lit > 200.0 && skipped < 1500.0, "{lit} {skipped}");
    }

    #[test]
    fn gpu_solid_view_matches_a_ray_caster_for_every_coloring_and_camera() {
        const SAMPLES: u32 = 3;

        let context = context();
        for camera in [camera_away_from_the_origin(), turned_camera()] {
            let eye = camera.transform.matrix().translation;
            let (scene, id, placed) = scene_with_gaps_in_the_identifiers(camera.clone());
            let surfaces = surfaces(&placed);
            for coloring in [
                SolidColoring::Material,
                SolidColoring::Object,
                SolidColoring::Random,
                SolidColoring::Texture,
            ] {
                let color = |surface: &Surface, _| {
                    let expected = expected_values(&placed, surface, eye);
                    let identifier = |wanted: Channel| {
                        let mut identifiers = expected.identifiers.iter();
                        color_of(identifiers.find(|(it, _)| *it == wanted).unwrap().1)
                    };
                    let color = match coloring {
                        SolidColoring::Material => identifier(Channel::Material),
                        SolidColoring::Object => identifier(Channel::Object),
                        SolidColoring::Random => identifier(Channel::Instance),
                        SolidColoring::Texture => expected.base_color?,
                    };
                    let light = light_on(expected.shading?, &camera);
                    Some(color.map(|component| component * light))
                };
                let mut target = target(id, View::Solid { coloring }, SAMPLES);
                target.sampling.seed = 5;
                compare(
                    &render_on(&context, &scene, &target),
                    SOLID_TOLERANCE,
                    |pixel| expected_mean(&surfaces, &camera, pixel, SAMPLES, color),
                );
            }
        }
    }

    #[test]
    fn gpu_studio_lights_move_with_the_camera() {
        let context = context();
        let expected: f64 = LIGHTS
            .iter()
            .map(|&(direction, strength)| 0.8 * strength * unit(direction)[2])
            .sum();
        let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let mut largest = 0.0_f64;
        for [right, up, back] in [[0, 1, 2], [1, 2, 0], [2, 0, 1]] {
            let turned = Affine3 {
                x_axis: axes[right],
                y_axis: axes[up],
                z_axis: axes[back],
                translation: [3.0, 4.0, 5.0],
            };
            let plane = Affine3 {
                translation: [0, 1, 2].map(|axis| turned.translation[axis] - axes[back][axis]),
                ..turned
            };
            let camera = Camera {
                transform: Transform::new(turned).unwrap(),
                ..camera()
            };
            let (scene, id) = scene(&[(square(10.0), plane)], camera);
            for color in colors(&render_on(
                &context,
                &scene,
                &target(id, View::default(), 1),
            )) {
                let error = length(minus(color, [expected; 3]));
                assert!(error < LIGHT_TOLERANCE, "{color:?}, not {expected}");
                largest = largest.max(error);
            }
        }
        println!("largest error {largest:e} of the studio lights");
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

    fn pixels_to_edges(
        (mesh, matrix): &(Mesh, Affine3),
        camera: &Camera,
        triangle: usize,
        position: [f64; 2],
    ) -> f64 {
        let view = camera.transform.matrix();
        let corners = mesh.triangles()[triangle].map(|index| {
            let point = mesh.points()[usize::try_from(index).unwrap()].to_f64();
            let turned = matrix.apply_linear(point);
            let world = [0, 1, 2]
                .map(|axis| turned[axis] + matrix.translation[axis] - view.translation[axis]);
            let [x, y, z] = view.inverse().apply_linear(world);
            let width = f64::from(camera.aperture[0]);
            let scale = f64::from(WIDTH) * f64::from(camera.focal_length) / (-z * width);
            [
                f64::from(WIDTH) / 2.0 + x * scale,
                f64::from(HEIGHT) / 2.0 - y * scale,
                0.0,
            ]
        });
        let position = [position[0], position[1], 0.0];
        let distances = [(0, 1), (1, 2), (2, 0)].map(|(from, to)| {
            let edge = minus(corners[to], corners[from]);
            let offset = minus(position, corners[from]);
            let along = (dot(offset, edge) / dot(edge, edge)).clamp(0.0, 1.0);
            length(minus(offset, edge.map(|component| component * along)))
        });
        distances.into_iter().fold(f64::INFINITY, f64::min)
    }

    #[test]
    fn gpu_wireframe_matches_the_projected_edges_of_the_triangles() {
        const SAMPLES: u32 = 2;

        let context = context();
        for camera in [camera_away_from_the_origin(), turned_camera()] {
            let (scene, id, placed) = scene_with_gaps_in_the_identifiers(camera.clone());
            let surfaces = surfaces(&placed);
            let line = |surface: &Surface, position| {
                let shape = &surfaces[surface.instance];
                let distance = pixels_to_edges(shape, &camera, surface.triangle, position);
                let is_certain = (distance - 0.5).abs() > LINE_MARGIN;
                is_certain.then_some([f64::from(u8::from(distance < 0.5)); 3])
            };
            let background = WireframeBackground::None;
            let mut target = target(id, View::Wireframe { background }, SAMPLES);
            target.sampling.seed = 5;
            let lines = render_on(&context, &scene, &target);
            compare(&lines, 0.0, |pixel| {
                expected_mean(&surfaces, &camera, pixel, SAMPLES, line)
            });

            let coloring = SolidColoring::Object;
            target.sampling.samples = NonZeroU32::MIN;
            let mut show = |view: View| {
                target.kernel = view.into();
                colors(&render_on(&context, &scene, &target))
            };
            let lines = show(View::Wireframe { background });
            let solid = show(View::Solid { coloring });
            let background = WireframeBackground::Solid(coloring);
            let both = show(View::Wireframe { background });
            for ((line, solid), both) in lines.into_iter().zip(solid).zip(both) {
                let shade = if line[0] > 0.5 { 0.15 } else { 1.0 };
                let error = length(minus(both, solid.map(|component| shade * component)));
                assert!(error < LIGHT_TOLERANCE, "{both:?} over {solid:?}");
            }
        }
    }

    #[test]
    fn gpu_wireframe_draws_lines_one_pixel_wide_at_every_distance() {
        let context = context();
        let far = 1.0e4;
        let halves = mesh(
            &[
                [0.0, -far, 0.0],
                [0.0, far, 0.0],
                [-far, 0.0, 0.0],
                [far, 0.0, 0.0],
            ],
            &[[0, 1, 2], [0, 3, 1]],
        );
        let background = WireframeBackground::None;
        for distance in [0.5, 5.0, 50.0, 500.0] {
            let placed = [(halves.clone(), at([0.0317 * distance, 0.0, -distance]))];
            let (scene, id) = scene(&placed, camera());
            let image = render_on(
                &context,
                &scene,
                &target(id, View::Wireframe { background }, 256),
            );
            let covered: f64 = colors(&image).iter().map(|color| color[0]).sum();
            let width = covered / f64::from(HEIGHT);
            println!("width {width} at the distance {distance}");
            assert!(
                (width - 1.0).abs() < WIDTH_TOLERANCE,
                "{width} at {distance}"
            );
        }
    }

    fn camera_above_the_ground() -> Camera {
        Camera {
            transform: Transform::new(Affine3 {
                x_axis: [1.0, 0.0, 0.0],
                y_axis: [0.0, 0.0, -1.0],
                z_axis: [0.0, 1.0, 0.0],
                translation: [100.0, 0.5, -20.0],
            })
            .unwrap(),
            aperture: [3.0, 2.0],
            ..camera()
        }
    }

    fn ground(up: f64) -> (Mesh, Affine3) {
        let matrix = Affine3 {
            x_axis: [up, 0.0, 0.0],
            y_axis: [0.0, 0.0, -1.0],
            z_axis: [0.0, up, 0.0],
            translation: [100.0, 0.0, -20.0],
        };
        (square(50.0), matrix)
    }

    fn occlusion(distance: f32) -> View {
        View::Occlusion {
            distance: Some(distance),
        }
    }

    const TURNS: [[[f64; 3]; 3]; 3] = [
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        [[0.8, -0.6, 0.0], [0.36, 0.48, -0.8], [0.48, 0.64, 0.6]],
        [[0.8, 0.6, 0.0], [-0.36, 0.48, 0.8], [0.48, -0.64, 0.6]],
    ];

    fn turned_scene(
        [x_axis, y_axis, z_axis]: [[f64; 3]; 3],
        placed: &[(Mesh, Affine3)],
        camera: Camera,
    ) -> (Scene, CameraId) {
        let turn = Affine3 {
            x_axis,
            y_axis,
            z_axis,
            translation: [0.0; 3],
        };
        let turned = |matrix: &Affine3| Affine3 {
            x_axis: turn.apply_linear(matrix.x_axis),
            y_axis: turn.apply_linear(matrix.y_axis),
            z_axis: turn.apply_linear(matrix.z_axis),
            translation: turn.apply_linear(matrix.translation),
        };
        let placed: Vec<(Mesh, Affine3)> = placed
            .iter()
            .map(|(mesh, matrix)| (mesh.clone(), turned(matrix)))
            .collect();
        let transform = Transform::new(turned(camera.transform.matrix())).unwrap();
        scene(
            &placed,
            Camera {
                transform,
                ..camera
            },
        )
    }

    #[test]
    fn gpu_occlusion_under_a_ceiling_is_the_part_of_the_rays_that_are_too_short() {
        let context = context();
        for (turn, up) in TURNS
            .into_iter()
            .flat_map(|turn| [(turn, 1.0), (turn, -1.0)])
        {
            let (ceiling, matrix) = ground(-1.0);
            let ceiling = (
                ceiling,
                Affine3 {
                    translation: [100.0, 1.0, -20.0],
                    ..matrix
                },
            );
            let (scene, id) = turned_scene(turn, &[ground(up), ceiling], camera_above_the_ground());
            for (distance, expected) in [(0.99, 1.0), (1.25, 0.64), (2.0, 0.25), (10.0, 0.01)] {
                let image = render_on(&context, &scene, &target(id, occlusion(distance), 64));
                let colors = colors(&image);
                assert!(colors.iter().all(is_grey));
                let visible = mean(colors.iter().map(|color| color[0]));
                println!("{visible} visible at the distance {distance}, not {expected}");
                assert!((visible - expected).abs() < CEILING_TOLERANCE, "{visible}");
            }
        }
    }

    #[test]
    fn gpu_occlusion_beside_a_wall_is_the_part_of_a_disk_behind_a_line() {
        const DISTANCE: f64 = 0.8;

        let context = context();
        let wall = Affine3 {
            x_axis: [0.0, 0.0, 1.0],
            y_axis: [0.0, 1.0, 0.0],
            z_axis: [-1.0, 0.0, 0.0],
            translation: [100.75, 0.0, -20.0],
        };
        let placed = [ground(1.0), (square(50.0), wall)];
        let width = usize::try_from(WIDTH).unwrap();
        let mut largest = (0.0, 0);
        for turn in TURNS {
            let (scene, id) = turned_scene(turn, &placed, camera_above_the_ground());
            let image = render_on(&context, &scene, &target(id, occlusion(0.8), 512));
            let colors = colors(&image);
            for column in 0..WIDTH {
                let [centre, _] = pixel_centre(column, 0);
                let to_wall = 1.5 * (1.0 - centre / f64::from(WIDTH));
                let line = to_wall / DISTANCE;
                let hidden = if line < 1.0 {
                    (line.acos() - line * (1.0 - line * line).sqrt()) / std::f64::consts::PI
                } else {
                    0.0
                };
                let rows = colors.chunks_exact(width);
                let visible = mean(rows.map(|row| row[usize::try_from(column).unwrap()][0]));
                let error = (visible - (1.0 - hidden)).abs();
                assert!(error < WALL_TOLERANCE, "column {column}: {visible}");
                if error > largest.0 {
                    largest = (error, column);
                }
            }
        }
        let (error, column) = largest;
        println!("largest error {error} beside the wall, in column {column}");
    }

    fn with_normal(mesh: &Mesh, normal: [f32; 3]) -> Mesh {
        let [x, y, z] = normal;
        Mesh::builder(
            mesh.points().to_vec(),
            vec![3; mesh.triangles().len()],
            mesh.triangles().as_flattened().to_vec(),
        )
        .normals(Interpolation::Constant, vec![Vec3 { x, y, z }])
        .build()
        .unwrap()
    }

    #[test]
    fn gpu_occlusion_follows_the_shading_normal() {
        let context = context();
        let (flat, matrix) = ground(1.0);
        let narrow = Camera {
            aperture: [0.3, 0.2],
            ..camera_above_the_ground()
        };
        for normal in [[0.6, 0.0, 0.8], [0.48, -0.64, 0.6]] {
            let placed = [(with_normal(&flat, normal), matrix)];
            let expected = f64::midpoint(1.0, f64::from(normal[2]));
            for turn in TURNS {
                let (scene, id) = turned_scene(turn, &placed, narrow.clone());
                let image = render_on(&context, &scene, &target(id, occlusion(5.0), 64));
                let visible = mean(colors(&image).iter().map(|color| color[0]));
                println!("{visible} visible with the normal {normal:?}, not {expected}");
                assert!((visible - expected).abs() < CEILING_TOLERANCE, "{visible}");
            }
        }
    }

    #[test]
    fn gpu_occlusion_has_no_shadow_on_a_triangle_without_a_normal() {
        let context = context();
        let far = 1.0e6;
        let narrow = mesh(
            &[
                [-far, -far, 0.0],
                [far + 0.0625, far - 0.0625, 0.0],
                [far - 0.0625, far + 0.0625, 0.0],
            ],
            &[[0, 1, 2]],
        );
        let slanted = with_normal(&narrow, [0.6, 0.0, 0.8]);
        let wall_outside_the_image = Affine3 {
            x_axis: [0.0, 1.0, 0.0],
            y_axis: [0.0, 0.0, 1.0],
            z_axis: [1.0, 0.0, 0.0],
            translation: [3.0, 0.0, -4.0],
        };
        let wall = (square(1.0), wall_outside_the_image);
        let shown = |mesh: &Mesh, others: &[(Mesh, Affine3)], view| {
            let placed = [&[(mesh.clone(), at([0.0, 0.0, -4.0]))], others].concat();
            let (scene, id) = scene(&placed, camera());
            let image = colors(&render_on(&context, &scene, &target(id, view, 16)));
            image.iter().map(|color| color[0]).collect::<Vec<_>>()
        };
        let color_of_a_hit = 0.8 * light_on([0.6, 0.0, 0.8], &camera());
        let hits = shown(&slanted, &[], View::default());
        assert!(hits.iter().sum::<f64>() > 10.0 * color_of_a_hit);
        for (mesh, others) in [(narrow, [wall].as_slice()), (slanted, &[])] {
            for (visible, hit) in shown(&mesh, others, occlusion(10.0)).iter().zip(&hits) {
                let expected = hit / color_of_a_hit;
                assert!(
                    (visible - expected).abs() < 1.0e-6,
                    "{visible}, not {expected}"
                );
            }
        }
    }

    #[test]
    fn gpu_occlusion_reaches_a_tenth_of_the_diagonal_without_a_distance() {
        const HEIGHT_OF_CEILING: f64 = 10.0;

        let context = context();
        let (ceiling, matrix) = ground(-1.0);
        let raised = Affine3 {
            translation: [100.0, HEIGHT_OF_CEILING, -20.0],
            ..matrix
        };
        let camera = camera_above_the_ground();
        let (scene, id) = scene(&[ground(1.0), (ceiling, raised)], camera);
        let view = View::Occlusion { distance: None };
        let image = render_on(&context, &scene, &target(id, view, 64));
        let visible = mean(colors(&image).iter().map(|color| color[0]));

        let diagonal = length([100.0, HEIGHT_OF_CEILING, 100.0]);
        let expected = (HEIGHT_OF_CEILING / (diagonal / 10.0)).powi(2);
        println!("{visible} visible, not {expected}");
        assert!((visible - expected).abs() < CEILING_TOLERANCE, "{visible}");
    }

    #[test]
    fn gpu_view_of_a_region_has_the_pixels_of_the_whole_image() {
        let context = context();
        let (scene, id, _) = scene_with_gaps_in_the_identifiers(camera_away_from_the_origin());
        for view in ALL_VIEWS {
            let mut target = target(id, view, 4);
            let whole = render_on(&context, &scene, &target).colors.unwrap().pixels;
            target.film.region = Some(Region {
                offset: [13, 21],
                size: [37, 18].map(count),
            });
            let part = render_on(&context, &scene, &target).colors.unwrap().pixels;
            let rows = whole.chunks_exact(usize::try_from(WIDTH).unwrap());
            let cut: Vec<[u32; 4]> = rows
                .skip(21)
                .take(18)
                .flat_map(|row| &row[13..13 + 37])
                .copied()
                .collect();
            assert_eq!(part, cut, "{view:?}");
            assert!(cut.iter().any(|&[red, ..]| red != 0), "{view:?}");
        }
    }

    #[test]
    fn gpu_view_repeats_its_image_and_changes_with_the_seed() {
        let context = context();
        let (scene, id, _) = scene_with_gaps_in_the_identifiers(camera_away_from_the_origin());
        for view in ALL_VIEWS {
            let shown = |seed| {
                let mut target = target(id, view, 3);
                target.sampling.seed = seed;
                render_on(&context, &scene, &target).colors.unwrap().pixels
            };
            assert_eq!(shown(1), shown(1), "{view:?}");
            assert_ne!(shown(1), shown(2), "{view:?}");
        }
    }

    fn render_passes(
        context: &GpuContext,
        scene: &Scene,
        target: &RenderTarget,
        passes: u32,
    ) -> RenderedImage {
        let mut render = Render::new(context, scene, target, &NodeLibrary::new()).unwrap();
        for samples in 1..=passes {
            let status = render.render_pass(&CancelToken::new()).unwrap();
            assert_eq!(status, PassStatus::Added { samples });
        }
        render.read_image().unwrap()
    }

    #[test]
    fn gpu_read_image_gives_the_mean_of_the_passes_so_far() {
        let context = context();
        let (scene, id, _) = scene_with_gaps_in_the_identifiers(camera_away_from_the_origin());
        let view = View::Occlusion { distance: None };
        let mut long = target(id, view, 8);
        long.aovs = vec![Channel::Object];
        let image = render_passes(&context, &scene, &long, 3);
        let short = render_on(&context, &scene, &target(id, view, 3));
        assert_eq!(colors(&image), colors(&short), "three of eight passes");
        assert_eq!(image.colors.as_ref().unwrap().samples, 3);
        assert!(
            layer(&image, Channel::Object)
                .iter()
                .any(|&[id, ..]| id != 0)
        );
        let single = colors(&render_on(&context, &scene, &target(id, view, 1)));
        assert!(
            single
                .iter()
                .flatten()
                .all(|it| [0.0, 1.0].map(f64::to_bits).contains(&it.to_bits()))
        );
        assert_ne!(colors(&image), single);
    }

    #[test]
    fn gpu_cancelled_view_keeps_its_image() {
        let context = context();
        let (scene, id) = scene(&[(square(1.0), at([0.0, 0.0, -2.0]))], camera());
        let target = target(id, View::default(), 2);
        let mut render = Render::new(&context, &scene, &target, &NodeLibrary::new()).unwrap();
        let token = CancelToken::new();
        let added = |render: &mut Render<'_>, samples| {
            let status = render.render_pass(&CancelToken::new()).unwrap();
            assert_eq!(status, PassStatus::Added { samples });
        };
        added(&mut render, 1);
        let image = render.read_image().unwrap();
        token.cancel();
        assert_eq!(render.render_pass(&token).unwrap(), PassStatus::Cancelled);
        assert_eq!(render.read_image().unwrap(), image);
        added(&mut render, 2);
        assert_ne!(render.read_image().unwrap(), image);
    }

    #[test]
    fn gpu_many_samples_add_no_rounding_error() {
        let context = context();
        let (scene, id) = scene(&[(square(10.0), at([0.0, 0.0, -1.0]))], camera());
        let shown = |samples| {
            let mut target = target(id, View::default(), samples);
            target.film.resolution = [count(8); 2];
            colors(&render_on(&context, &scene, &target))
        };
        let [first, ..] = shown(1)[0];
        let mut largest = 0.0_f64;
        for color in shown(4096) {
            for component in color {
                let error = (component - first).abs() / first;
                assert!(error < SUM_TOLERANCE, "{component}, not {first}");
                largest = largest.max(error);
            }
        }
        println!("largest relative error {largest:e} of 4096 samples");
    }

    fn scene_with_an_unsupported_material() -> (Scene, CameraId) {
        let (mut scene, id) = scene(&[(square(10.0), at([0.0, 0.0, -4.0]))], camera());
        let object = scene.objects().next().unwrap().0;
        let mut edit = scene.edit();
        let nodes = vec![node("Glass", "ND_dielectric_bsdf", &[])];
        let glass = edit.add_material(material("Glass", nodes, "out")).unwrap();
        edit.set_object_materials(object, vec![Some(glass)])
            .unwrap();
        edit.commit().unwrap();
        (scene, id)
    }

    #[test]
    fn gpu_render_needs_a_supported_material_only_where_the_image_shows_it() {
        let (scene, id) = scene_with_an_unsupported_material();
        let context = context();
        for view in ALL_VIEWS {
            let mut target = target(id, view, 1);
            target.aovs = vec![Channel::Depth, Channel::Material];
            let render = Render::new(&context, &scene, &target, &NodeLibrary::new()).map(|_| ());
            let texture = View::Solid {
                coloring: SolidColoring::Texture,
            };
            if view == texture {
                let error = render.unwrap_err();
                assert_eq!(error.kind(), ErrorKind::UnsupportedMaterial);
                assert!(error.to_string().contains("ND_dielectric_bsdf"), "{error}");
            } else {
                render.unwrap();
            }
        }

        let mut target = target(id, View::Channel(Channel::Depth), 1);
        target.aovs = vec![Channel::Material];
        let image = render_on(&context, &scene, &target);
        assert!(image.colors.is_none());
        assert!(layer(&image, Channel::Material).iter().all(|it| it[0] == 1));
        target.aovs.push(Channel::Opacity);
        let error = Render::new(&context, &scene, &target, &NodeLibrary::new()).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::UnsupportedMaterial);
    }

    #[test]
    fn gpu_override_gives_every_surface_the_default_material() {
        let context = context();
        let camera = camera_away_from_the_origin();
        let (scene, id, _) = scene_with_gaps_in_the_identifiers(camera);
        let coloring = SolidColoring::Material;
        let mut target = target(id, View::Solid { coloring }, 1);
        target.aovs = vec![
            Channel::Facing,
            Channel::Material,
            Channel::BaseColor,
            Channel::Emission,
            Channel::Roughness,
            Channel::Ior,
        ];
        target.material_override = MaterialOverride::Default;
        let image = render_on(&context, &scene, &target);
        let numbers = |values: [f32; 3]| {
            let [x, y, z] = values.map(f32::to_bits);
            [x, y, z, 0]
        };
        for (index, facing) in layer(&image, Channel::Facing).iter().enumerate() {
            let is_hit = facing[0] != 0;
            for (channel, value) in [
                (Channel::Material, [0.0; 3]),
                (Channel::BaseColor, [0.8; 3]),
                (Channel::Emission, [0.0; 3]),
                (Channel::Roughness, [0.3, 0.0, 0.0]),
                (Channel::Ior, [1.5, 0.0, 0.0]),
            ] {
                let expected = numbers(if is_hit { value } else { [0.0; 3] });
                assert_eq!(layer(&image, channel)[index], expected, "{channel}");
            }
        }
        assert!(colors(&image).iter().all(is_grey));

        let (scene, id) = scene_with_an_unsupported_material();
        target.camera = id;
        let image = render_on(&context, &scene, &target);
        let colors = layer(&image, Channel::BaseColor).iter();
        assert!(colors.copied().all(|it| it == numbers([0.8; 3])));
    }
}
