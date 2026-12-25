mod gpu {
    use std::num::NonZeroU32;

    use crate::ErrorKind;
    use crate::gpu::{GpuContext, GpuOptions};
    use crate::math::{Affine3, cross, dot};
    use crate::output::RenderedImage;
    use crate::render::testing::{camera, mesh, scene, triangle};
    use crate::render::{Channel, PassStatus, Render, RenderTarget};
    use crate::scene::{Camera, CameraId, Mesh, Scene, Transform};

    const WIDTH: u32 = 96;
    const HEIGHT: u32 = 64;

    const DEPTH_TOLERANCE: f64 = 2.0e-5;
    const NORMAL_TOLERANCE: f64 = 2.0e-6;
    const EDGE_MARGIN: f64 = 1.0e-3;

    struct Surface {
        depth: f64,
        normal: [f64; 3],
    }

    enum Expected {
        Surface(Surface),
        Nothing,
        Uncertain,
    }

    fn target(camera: CameraId) -> RenderTarget {
        let mut target = RenderTarget::new(camera);
        target.film.resolution = [WIDTH, HEIGHT].map(|side| NonZeroU32::new(side).unwrap());
        target.aovs = vec![Channel::NormalGeometric, Channel::Depth];
        target
    }

    fn render(scene: &Scene, camera: CameraId) -> RenderedImage {
        let context = GpuContext::new(&GpuOptions::default()).unwrap();
        let mut render = Render::new(&context, scene, &target(camera)).unwrap();
        while render.render_pass().unwrap() != PassStatus::Finished {}
        render.read_image().unwrap()
    }

    fn pixels(image: &RenderedImage, channel: Channel) -> Vec<[f32; 3]> {
        let layer = image
            .layers
            .iter()
            .find(|layer| layer.channel == channel)
            .unwrap();
        assert_eq!(layer.pixels.len(), usize::try_from(WIDTH * HEIGHT).unwrap());
        let vector = |&[x, y, z, _]: &[u32; 4]| [x, y, z].map(f32::from_bits);
        layer.pixels.iter().map(vector).collect()
    }

    fn length(vector: [f64; 3]) -> f64 {
        dot(vector, vector).sqrt()
    }

    fn minus(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
        [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
    }

    fn film_ray(camera: &Camera, column: u32, row: u32) -> [f64; 3] {
        let [width, height] = [WIDTH, HEIGHT].map(f64::from);
        let film_width = f64::from(camera.aperture[0]);
        let film_height = film_width * height / width;
        let [shift_x, shift_y] = camera.aperture_offset.map(f64::from);
        [
            film_width * ((f64::from(column) + 0.5) / width - 0.5) + shift_x,
            film_height * (0.5 - (f64::from(row) + 0.5) / height) + shift_y,
            -f64::from(camera.focal_length),
        ]
    }

    fn cast(placed: &[(Mesh, Affine3)], camera: &Camera, column: u32, row: u32) -> Expected {
        let view = camera.transform.matrix();
        let local = film_ray(camera, column, row);
        let direction = view.apply_linear(local);
        let axis_length = length(view.z_axis);
        let [near, far] = camera.clipping_range.map(f64::from);

        let mut nearest: Option<Surface> = None;
        for (mesh, matrix) in placed {
            let facing = dot(matrix.x_axis, cross(matrix.y_axis, matrix.z_axis)).signum();
            let to_camera = minus(matrix.translation, view.translation);
            for corners in mesh.triangles().iter() {
                let [a, b, c] = corners.map(|index| {
                    let point = mesh.points()[usize::try_from(index).unwrap()];
                    let turned = matrix.apply_linear([point.x, point.y, point.z].map(f64::from));
                    [0, 1, 2].map(|axis| turned[axis] + to_camera[axis])
                });
                let normal = cross(minus(b, a), minus(c, a));
                let size = dot(normal, normal);
                let steepness = dot(normal, direction);
                if steepness == 0.0 {
                    continue;
                }
                let distance = dot(normal, a) / steepness;
                let point = direction.map(|component| component * distance);
                let margin = [(a, b), (b, c), (c, a)]
                    .map(|(from, to)| {
                        dot(cross(minus(to, from), minus(point, from)), normal) / size
                    })
                    .into_iter()
                    .fold(f64::INFINITY, f64::min);
                let along_axis = distance * -local[2] * axis_length;
                if margin < -EDGE_MARGIN || !(near..=far).contains(&along_axis) {
                    continue;
                }
                if margin < EDGE_MARGIN {
                    return Expected::Uncertain;
                }
                let depth = distance * length(direction);
                if nearest.as_ref().is_none_or(|found| depth < found.depth) {
                    let scale = facing / size.sqrt();
                    nearest = Some(Surface {
                        depth,
                        normal: normal.map(|component| component * scale),
                    });
                }
            }
        }
        nearest.map_or(Expected::Nothing, Expected::Surface)
    }

    fn compare(image: &RenderedImage, expected: impl Fn(u32, u32) -> Expected) -> [usize; 3] {
        let depths = pixels(image, Channel::Depth);
        let normals = pixels(image, Channel::NormalGeometric);
        let coordinates = (0..HEIGHT).flat_map(|row| (0..WIDTH).map(move |column| (column, row)));
        let [mut hits, mut misses, mut skipped] = [0; 3];
        let [mut depth_error, mut normal_error] = [0.0_f64; 2];
        for (((column, row), [depth, ..]), normal) in coordinates.zip(depths).zip(normals) {
            match expected(column, row) {
                Expected::Uncertain => skipped += 1,
                Expected::Nothing => {
                    misses += 1;
                    assert_eq!(depth.to_bits(), f32::INFINITY.to_bits(), "{column},{row}");
                    assert_eq!(normal.map(f32::to_bits), [0; 3], "{column},{row}");
                }
                Expected::Surface(surface) => {
                    hits += 1;
                    let off = (f64::from(depth) - surface.depth).abs() / surface.depth;
                    assert!(
                        off <= DEPTH_TOLERANCE,
                        "{column},{row}: depth {depth}, not {}",
                        surface.depth
                    );
                    depth_error = depth_error.max(off);
                    let off = length(minus(normal.map(f64::from), surface.normal));
                    assert!(
                        off <= NORMAL_TOLERANCE,
                        "{column},{row}: normal {normal:?}, not {:?}",
                        surface.normal
                    );
                    normal_error = normal_error.max(off);
                }
            }
        }
        println!(
            "{hits} hits, {misses} misses, {skipped} skipped, largest errors: depth {depth_error:e}, normal {normal_error:e}"
        );
        [hits, misses, skipped]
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

    fn at(translation: [f64; 3]) -> Affine3 {
        Affine3 {
            translation,
            ..Affine3::IDENTITY
        }
    }

    #[test]
    fn gpu_render_shows_the_depth_and_the_front_of_a_plane_from_both_sides() {
        const DISTANCE: f64 = 4.0;

        let camera = Camera {
            focal_length: 0.8,
            aperture_offset: [0.125, -0.25],
            ..camera()
        };
        let turned = Affine3 {
            x_axis: [-1.0, 0.0, 0.0],
            z_axis: [0.0, 0.0, -1.0],
            ..at([0.0, 0.0, -DISTANCE])
        };
        for (matrix, front) in [(at([0.0, 0.0, -DISTANCE]), 1.0), (turned, -1.0)] {
            let (scene, id) = scene(&[(square(100.0), matrix)], camera.clone());
            let counts = compare(&render(&scene, id), |column, row| {
                let [x, y, z] = film_ray(&camera, column, row);
                Expected::Surface(Surface {
                    depth: DISTANCE * (x * x + y * y + z * z).sqrt() / -z,
                    normal: [0.0, 0.0, front],
                })
            });
            assert_eq!(counts, [6144, 0, 0]);
        }
    }

    #[test]
    fn gpu_render_shows_a_triangle_and_nothing_around_it() {
        let placed = [(triangle(), at([-0.4, -0.3, -1.5]))];
        let (scene, id) = scene(&placed, camera());
        let [hits, misses, skipped] = compare(&render(&scene, id), |column, row| {
            cast(&placed, &camera(), column, row)
        });
        assert!(hits > 500 && misses > 500 && skipped < 100);
    }

    #[test]
    fn gpu_render_matches_a_ray_caster_for_mirrored_instances_far_from_the_origin() {
        let far = [3.0e7, -2.0e7, 5.0e7];
        let near_far = |offset: [f64; 3]| [0, 1, 2].map(|axis| far[axis] + offset[axis]);
        let corner = mesh(
            &[
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
            ],
            &[[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        );
        let sheared = |x_scale: f64, offset| Affine3 {
            x_axis: [0.8 * x_scale, 0.6 * x_scale, 0.0],
            y_axis: [-0.9, 1.2, 0.3],
            z_axis: [0.1, 0.0, 0.7],
            translation: near_far(offset),
        };
        let placed = [
            (corner.clone(), sheared(-1.5, [0.25, -0.5, -4.0])),
            (corner.clone(), sheared(0.75, [0.5, 0.1, -5.0])),
            (corner, sheared(2.0, [-1.5, -1.0, -6.0])),
            (square(1.0), at(near_far([0.0, 0.0, -7.0]))),
        ];
        let camera = Camera {
            transform: Transform::new(Affine3 {
                x_axis: [2.88, 0.0, 0.84],
                y_axis: [0.0, 3.0, 0.0],
                z_axis: [-0.84, 0.0, 2.88],
                translation: near_far([-1.25, 0.1, 0.5]),
            })
            .unwrap(),
            focal_length: 1.5,
            aperture_offset: [0.05, 0.02],
            ..camera()
        };
        let (scene, id) = scene(&placed, camera.clone());
        let [hits, misses, skipped] = compare(&render(&scene, id), |column, row| {
            cast(&placed, &camera, column, row)
        });
        assert!(hits > 1000 && misses > 1000 && skipped < 300);
    }

    #[test]
    fn gpu_render_clips_along_the_axis_of_the_camera() {
        let camera = Camera {
            aperture: [4.0, 4.0],
            clipping_range: [2.0, 5.0],
            ..camera()
        };
        let slope = Affine3 {
            x_axis: [1.0, 0.0, 1.5],
            ..at([0.0, 0.0, -3.5])
        };
        let placed = [(square(50.0), slope), (square(0.5), at([0.0, 0.0, -1.0]))];
        let (scene, id) = scene(&placed, camera.clone());
        let [hits, misses, _] = compare(&render(&scene, id), |column, row| {
            cast(&placed, &camera, column, row)
        });
        assert!(hits > 500 && misses > 500);
    }

    #[test]
    fn gpu_render_of_an_empty_scene_has_no_surface() {
        let (scene, id) = scene(&[], camera());
        let counts = compare(&render(&scene, id), |_, _| Expected::Nothing);
        assert_eq!(counts, [0, 6144, 0]);
    }

    #[test]
    fn gpu_read_image_needs_a_complete_pass() {
        let context = GpuContext::new(&GpuOptions::default()).unwrap();
        let (scene, id) = scene(&[(triangle(), Affine3::IDENTITY)], camera());
        let mut render = Render::new(&context, &scene, &target(id)).unwrap();
        let error = render.read_image().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NoCompletePass);

        assert_eq!(
            render.render_pass().unwrap(),
            PassStatus::Added { samples: 1 }
        );
        assert_eq!(render.render_pass().unwrap(), PassStatus::Finished);
        assert!(render.read_image().is_ok());
    }
}
