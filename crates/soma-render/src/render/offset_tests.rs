mod gpu {
    use std::num::NonZeroU32;

    use slango::Buffer;

    use crate::gpu::GpuContext;
    use crate::gpu::kernel::KernelSource;
    use crate::math::{Affine3, cross, dot, scaled, unit};
    use crate::node::NodeLibrary;
    use crate::render::testing::{camera, context, cube, layer, mesh, render_on, scene};
    use crate::render::{Channel, Render, RenderTarget, View};
    use crate::scene::{Camera, Mesh, Transform};

    const RESOLUTION: [u32; 2] = [96, 64];
    const SAMPLES: u32 = 16;
    const CORNERS: [[f64; 3]; 4] = [
        [-0.5, -0.5, 0.0],
        [0.5, -0.5, 0.0],
        [0.5, 0.5, 0.0],
        [-0.5, 0.5, 0.0],
    ];

    const LARGEST_OFFSET: f64 = 1.0 / 131_072.0;
    const TILT_OF_A_NORMAL: f64 = 4.0 / 16_777_216.0;

    const PROBE: KernelSource = KernelSource {
        file: "offset.slang",
        body: r#"
import soma.camera;
import soma.random;
import soma.scene;
import soma.tracer;

struct ProbeInputs
{
    ConstantBuffer<SceneData> scene;
    ConstantBuffer<Frame> frame;
}

struct ProbeOutputs
{
    RWStructuredBuffer<uint4> counts;
}

ParameterBlock<ProbeInputs> inputs;
ParameterBlock<ProbeOutputs> outputs;

float3 directionBeside(float3 normal, float3 edge, float4 random)
{
    float cosine = random.z < 0.5 ? random.x : exp2(-24.0 * random.x);
    float3 other = abs(normal.x) < 0.5 ? float3(1.0, 0.0, 0.0) : float3(0.0, 1.0, 0.0);
    float3 across = normalize(cross(normal, other));
    float angle = 6.28318530717958647692 * random.y;
    float3 along = cos(angle) * across + sin(angle) * cross(normal, across);
    if (random.w < 0.5)
        along = random.y < 0.5 ? edge : -edge;
    return normalize(sqrt(1.0 - cosine * cosine) * along + cosine * normal);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void leave(uint3 thread : SV_DispatchThreadID)
{
    uint2 pixel = thread.xy;
    if (!inputs.frame.contains(pixel))
        return;
    uint index = inputs.frame.indexInRegion(pixel);
    uint4 counts = uint4(0);
    float largestOffset = 0.0;
    for (uint sample = 0; sample < 64; sample++)
    {
        SampleId id = { sample, 0, 0 };
        float4 film = randomNumbers(index, id, RandomSet.Camera, 0);
        Ray cameraRay = cameraRay(inputs.frame.camera, float2(pixel) + film.xy);
        Hit hit = closestHit(inputs.scene, cameraRay);
        if (!hit.isFound)
            continue;
        SurfacePoint point = surfacePoint(inputs.scene, hit, cameraRay.direction);
        float3 edge = unitVector(triangleCorners(inputs.scene, hit).edges[0]);
        for (uint side = 0; side < 2; side++)
        {
            float3 normal = side == 0 ? point.geometricNormal : -point.geometricNormal;
            Ray ray;
            ray.origin = leaveSurface(inputs.scene, hit, point, side == 0);
            ray.direction =
                directionBeside(normal, edge, randomNumbers(index, id, RandomSet.Direction, side));
            ray.nearest = 0.0;
            ray.farthest = 1.0e30;
            counts.x += 1;
            counts.y += closestHit(inputs.scene, ray).isFound ? 1 : 0;
            counts.z += isOccludedAfterLeaving(inputs.scene, ray) ? 1 : 0;
            counts.z += closestHitAfterLeaving(inputs.scene, ray).isFound ? 1 : 0;
            largestOffset = max(largestOffset, length(ray.origin - point.position));
        }
    }
    counts.w = asuint(largestOffset);
    outputs.counts[index] = counts;
}

Hit besideAnEdge(SceneData scene, Hit hit, float distance, float2 random)
{
    TriangleCorners triangle = triangleCorners(scene, hit);
    uint edge = min(uint(3.0 * random.x), 2);
    float3 along = triangle.edges[edge];
    float weight = distance * length(along) / length(cross(along, triangle.edges[(edge + 1) % 3]));
    float place = 0.01 + 0.98 * random.y;
    float3 weights;
    weights[edge] = (1.0 - weight) * (1.0 - place);
    weights[(edge + 1) % 3] = (1.0 - weight) * place;
    weights[(edge + 2) % 3] = weight;
    hit.barycentrics = weights.yz;
    return hit;
}

[shader("compute")]
[numthreads(8, 8, 1)]
void leaveWall(uint3 thread : SV_DispatchThreadID)
{
    uint2 pixel = thread.xy;
    if (!inputs.frame.contains(pixel))
        return;
    uint index = inputs.frame.indexInRegion(pixel);
    uint4 counts = uint4(0);
    for (uint sample = 0; sample < 64; sample++)
    {
        SampleId id = { sample, 0, 0 };
        float4 film = randomNumbers(index, id, RandomSet.Camera, 0);
        Ray cameraRay = cameraRay(inputs.frame.camera, float2(pixel) + film.xy);
        Hit wall = closestHit(inputs.scene, cameraRay);
        if (!wall.isFound)
            continue;
        SurfacePoint point = surfacePoint(inputs.scene, wall, cameraRay.direction);
        float offset = length(leaveSurface(inputs.scene, wall, point, true) - point.position);
        for (uint distance = 0; distance < 3; distance++)
        {
            Hit start = besideAnEdge(inputs.scene, wall, 2.0 * float(distance) * offset, film.zw);
            point = surfacePoint(inputs.scene, start, cameraRay.direction);
            float3 edge = unitVector(triangleCorners(inputs.scene, start).edges[0]);
            float4 random = randomNumbers(index, id, RandomSet.Direction, distance);
            Ray ray;
            ray.origin = leaveSurface(inputs.scene, start, point, point.isFront);
            ray.direction = directionBeside(
                point.isFront ? point.geometricNormal : -point.geometricNormal, edge, random);
            ray.nearest = 0.0;
            ray.farthest = 1.0e30;
            Hit hit = closestHitAfterLeaving(inputs.scene, ray);
            bool isOtherWall = hit.isFound && hit.triangle / 2 != wall.triangle / 2;
            counts[distance] += isOtherWall ? 0 : 1;
        }
        counts.w += 1;
    }
    outputs.counts[index] = counts;
}
"#,
        color: None,
    };

    struct Probe {
        rays: u64,
        hits: u64,
        accepted_hits: u64,
        offset: f64,
    }

    fn probe(context: &GpuContext, placed: &[(Mesh, Affine3)], camera: Camera) -> Probe {
        let counts = run(context, "leave", placed, camera);
        let total = |index: usize| counts.iter().map(|it| u64::from(it[index])).sum();
        let offsets = counts.iter().map(|it| f64::from(f32::from_bits(it[3])));
        Probe {
            rays: total(0),
            hits: total(1),
            accepted_hits: total(2),
            offset: offsets.fold(0.0, f64::max),
        }
    }

    fn run(
        context: &GpuContext,
        entry_point: &str,
        placed: &[(Mesh, Affine3)],
        camera: Camera,
    ) -> Vec<[u32; 4]> {
        let (scene, id) = scene(placed, camera);
        let mut target = RenderTarget::new(id);
        target.film.resolution = RESOLUTION.map(|size| NonZeroU32::new(size).unwrap());
        let render = Render::new(context, &scene, &target, &NodeLibrary::new()).unwrap();
        let [width, height] = RESOLUTION;
        let count = usize::try_from(width * height).unwrap();
        let counts = Buffer::<[u32; 4]>::zeroed(context.device(), count).unwrap();
        let module = context.load_kernel(&PROBE, None).unwrap();
        let mut call = module.kernel(entry_point).unwrap().call();
        render.pass(0, &|| false).bind_scene(&mut call);
        call.bind("outputs.counts", &counts)
            .dispatch([width, height, 1])
            .unwrap();
        counts.read().unwrap()
    }

    struct Surface {
        points: Vec<[f64; 3]>,
        triangles: Vec<[u32; 3]>,
        matrix: Affine3,
        target: [f64; 3],
        radius: f64,
        width: f64,
    }

    #[derive(Clone, Copy)]
    struct Eye {
        height: f64,
        degrees: f64,
        is_behind: bool,
    }

    fn combine(factors: [f64; 3], [a, b, c]: [[f64; 3]; 3]) -> [f64; 3] {
        [0, 1, 2].map(|axis| factors[0] * a[axis] + factors[1] * b[axis] + factors[2] * c[axis])
    }

    fn sum(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
        [0, 1, 2].map(|axis| a[axis] + b[axis])
    }

    fn turn() -> [[f64; 3]; 3] {
        let x = unit([0.61, 0.35, -0.71]);
        let y = unit(cross([0.2, -0.9, 0.4], x));
        [x, y, cross(x, y)]
    }

    fn turned(scale: [f64; 3]) -> Affine3 {
        let [x, y, z] = turn();
        Affine3 {
            x_axis: scaled(x, scale[0]),
            y_axis: scaled(y, scale[1]),
            z_axis: scaled(z, scale[2]),
            translation: [0.0; 3],
        }
    }

    fn square(size: f64, matrix: Affine3) -> Surface {
        Surface {
            points: CORNERS.map(|corner| scaled(corner, size)).to_vec(),
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            matrix,
            target: [0.0; 3],
            radius: 0.4,
            width: 1.0,
        }
    }

    fn turned_triangle(size: f64, width: f64) -> Surface {
        let corners = [
            [-0.5, -0.5 * width, 0.0],
            [0.5, -0.5 * width, 0.0],
            [0.1, 0.5 * width, 0.0],
        ];
        let points = corners.map(|corner| scaled(combine(corner, turn()), size));
        let third = sum(sum(points[0], points[1]), points[2]);
        Surface {
            points: points.to_vec(),
            triangles: vec![[0, 1, 2]],
            matrix: Affine3::IDENTITY,
            target: scaled(third, 1.0 / 3.0),
            radius: 0.3,
            width,
        }
    }

    fn moved(mut surface: Surface, by: [f64; 3]) -> Surface {
        surface.matrix.translation = sum(surface.matrix.translation, by);
        surface
    }

    impl Surface {
        fn mesh(&self) -> Mesh {
            let points: Vec<[f32; 3]> = self.points.iter().map(|it| it.map(single)).collect();
            mesh(&points, &self.triangles)
        }

        fn camera(&self, eye: Eye) -> Camera {
            let [a, b, c] = self.triangles[0].map(|index| {
                let index = usize::try_from(index).unwrap();
                self.matrix.apply_linear(self.points[index])
            });
            let edge = sum(b, scaled(a, -1.0));
            let across = sum(c, scaled(a, -1.0));
            let along = unit(edge);
            let up = unit(cross(edge, across));
            let up = scaled(up, if eye.is_behind { -1.0 } else { 1.0 });
            let beside = cross(up, along);
            let (sine, cosine) = eye.degrees.to_radians().sin_cos();
            let back = sum(scaled(up, cosine), scaled(along, sine));

            let third = sum(across, scaled(edge, -1.0));
            let longest = [edge, across, third].map(|edge| dot(edge, edge));
            let longest = longest.into_iter().fold(0.0, f64::max).sqrt();
            let altitude = dot(across, beside).abs() * dot(edge, edge).sqrt() / longest;
            let radius = self.radius * altitude;
            let distance = eye.height * radius;
            let film = (0.6 * cosine).min(radius * cosine * cosine / distance);
            let target = sum(
                self.matrix.apply_linear(self.target),
                self.matrix.translation,
            );
            Camera {
                transform: Transform::new(Affine3 {
                    x_axis: beside,
                    y_axis: cross(back, beside),
                    z_axis: back,
                    translation: sum(target, scaled(back, distance)),
                })
                .unwrap(),
                aperture: [single(film); 2],
                clipping_range: [0.0, 1.0e12],
                ..camera()
            }
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "the scene and the camera hold some numbers in single precision"
    )]
    fn single(value: f64) -> f32 {
        value as f32
    }

    fn hidden_rays(
        context: &GpuContext,
        name: &str,
        placed: &[(Mesh, Affine3)],
        camera: Camera,
    ) -> f64 {
        let (scene, id) = scene(placed, camera);
        let mut target = RenderTarget::new(id);
        target.film.resolution = RESOLUTION.map(|size| NonZeroU32::new(size).unwrap());
        target.kernel = View::Occlusion {
            distance: Some(1.0e12),
        }
        .into();
        target.sampling.samples = NonZeroU32::new(SAMPLES).unwrap();
        target.aovs = vec![Channel::Facing];
        let image = render_on(context, &scene, &target);
        assert!(
            layer(&image, Channel::Facing).iter().all(|it| it[0] != 0),
            "the surface {name} does not fill the image"
        );
        let visible = image.colors.as_ref().unwrap().pixels.iter();
        let hidden = visible.map(|color| 1.0 - f64::from(f32::from_bits(color[0])));
        f64::from(SAMPLES) * hidden.sum::<f64>()
    }

    fn eyes() -> [Eye; 5] {
        let eye = |height, degrees, is_behind| Eye {
            height,
            degrees,
            is_behind,
        };
        [
            eye(0.01, 20.0, false),
            eye(0.3, 5.0, true),
            eye(0.03, 80.0, true),
            eye(0.3, 89.0, false),
            eye(1000.0, 45.0, false),
        ]
    }

    fn surfaces() -> Vec<(String, Surface)> {
        let mut surfaces = Vec::new();
        for size in [1.0, 10.0, 100.0, 1.0e3, 1.0e4, 1.0e5] {
            surfaces.push((format!("flat {size}"), square(size, Affine3::IDENTITY)));
            surfaces.push((format!("turned {size}"), square(size, turned([1.0; 3]))));
            surfaces.push((format!("turned points {size}"), turned_triangle(size, 1.0)));
        }
        for width in [0.1, 0.01, 0.001] {
            surfaces.push((format!("narrow {width}"), turned_triangle(100.0, width)));
        }
        for scale in [1.0e-6, 1.0e-3, 1.0e3, 1.0e6] {
            surfaces.push((format!("scale {scale}"), square(1.0, turned([scale; 3]))));
            surfaces.push((
                format!("scale {scale} of turned points"),
                Surface {
                    matrix: turned([scale; 3]),
                    ..turned_triangle(10.0, 1.0)
                },
            ));
        }
        for scale in [
            [-1.0, 1.0, 1.0],
            [1.0, 1.0, -30.0],
            [1.0, 200.0, 0.01],
            [0.001, 1.0, 50.0],
        ] {
            surfaces.push((format!("scales {scale:?}"), square(20.0, turned(scale))));
            surfaces.push((
                format!("scales {scale:?} of turned points"),
                Surface {
                    matrix: turned(scale),
                    ..turned_triangle(20.0, 1.0)
                },
            ));
        }
        let far = [1.0e6, -3.0e5, 7.0e5];
        surfaces.push((
            "far from the origin".to_owned(),
            moved(square(10.0, turned([1.0; 3])), far),
        ));
        let mut shifted = turned_triangle(10.0, 1.0);
        shifted.points = shifted
            .points
            .iter()
            .map(|&point| sum(point, scaled(far, 0.01)))
            .collect();
        shifted.target = sum(shifted.target, scaled(far, 0.01));
        surfaces.push(("points far from the origin".to_owned(), shifted));
        surfaces
    }

    const RAYS: u64 = 96 * 64 * 64 * 2;

    #[test]
    fn gpu_no_ray_hits_the_surface_that_it_leaves() {
        let context = context();
        let mut failures = Vec::new();
        for (name, surface) in surfaces() {
            for eye in eyes() {
                let placed = [(surface.mesh(), surface.matrix)];
                let found = probe(&context, &placed, surface.camera(eye));
                assert_eq!(found.rays, RAYS, "{name} does not fill the image");
                if found.hits > 0 || found.accepted_hits > 0 {
                    failures.push(format!(
                        "{name}, height {}, {} degrees: {} hits",
                        eye.height, eye.degrees, found.hits
                    ));
                }
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn gpu_no_ray_hits_a_large_triangle_beside_a_tiny_one() {
        let context = context();
        let mut false_hits = 0;
        for matrix in [Affine3::IDENTITY, turned([1.0; 3]), turned([3.0, 0.2, 1.0])] {
            for start in [0.0, 300.0] {
                let surface = Surface {
                    points: vec![
                        [start, 0.0, 0.0],
                        [start, -0.01, 0.0],
                        [start + 0.01, 0.0, 0.0],
                        [-1000.0, 0.0, 0.0],
                        [1000.0, 0.0, 0.0],
                        [0.0, 1000.0, 0.0],
                    ],
                    triangles: vec![[0, 1, 2], [3, 4, 5]],
                    matrix,
                    target: [start + 0.004, -0.0005, 0.0],
                    radius: 0.3,
                    width: 1.0,
                };
                for degrees in [20.0, 85.0] {
                    let eye = Eye {
                        height: 1.0,
                        degrees,
                        is_behind: false,
                    };
                    let placed = [(surface.mesh(), surface.matrix)];
                    let found = probe(&context, &placed, surface.camera(eye));
                    false_hits += found.hits;
                    assert_eq!((found.rays, found.accepted_hits), (RAYS, 0));

                    let enclosed = [placed, [(skewed_box(1.0e4), matrix)]].concat();
                    let found = probe(&context, &enclosed, surface.camera(eye));
                    assert_eq!((found.rays, found.accepted_hits), (RAYS, 2 * RAYS));
                }
            }
        }
        assert!(false_hits > 0, "nothing reached the check");
    }

    fn skewed_box(size: f64) -> Mesh {
        cube(|[x, y, z]| {
            let skewed = [x + 0.3 * y, y - 0.2 * z, z + 0.1 * x];
            scaled(combine(skewed, turn()), size).map(single)
        })
    }

    #[test]
    fn gpu_no_ray_leaves_a_closed_box_from_an_offset_beside_an_edge() {
        let context = context();
        let mut lost_at_an_edge = 0;
        for size in [1.0, 37.7, 1234.5] {
            for matrix in [Affine3::IDENTITY, turned([1.0; 3])] {
                let camera = Camera {
                    aperture: [6.0; 2],
                    ..camera()
                };
                let counts = run(&context, "leaveWall", &[(skewed_box(size), matrix)], camera);
                let total = |index: usize| counts.iter().map(|it| u64::from(it[index])).sum();
                let lost: [u64; 4] = [0, 1, 2, 3].map(total);
                println!("size {size}: {lost:?}");
                assert_eq!(lost[3], RAYS / 2);
                assert_eq!(lost[1..3], [0, 0], "size {size}, two and four offsets away");
                lost_at_an_edge += lost[0];
            }
        }
        assert!(lost_at_an_edge > 0, "the edges are not a hard case");
    }

    #[test]
    fn gpu_offset_is_small_beside_the_scene() {
        let context = context();
        let mut largest = (0.0, String::new());
        let mut check = |name: &str, surface: &Surface, eye: Eye| {
            let camera = surface.camera(eye);
            let matrix = &surface.matrix;
            let length = |vector: [f64; 3]| dot(vector, vector).sqrt();
            let axes = [matrix.x_axis, matrix.y_axis, matrix.z_axis].map(length);
            let scale = axes.into_iter().fold(0.0, f64::max);
            let to_camera = scaled(camera.transform.matrix().translation, -1.0);
            let sizes = surface.points.iter().flat_map(|&point| {
                let world = sum(matrix.apply_linear(point), matrix.translation);
                [scale * length(point), length(sum(world, to_camera))]
            });
            let size = sizes.fold(0.0, f64::max);
            let placed = [(surface.mesh(), surface.matrix)];
            let offset = probe(&context, &placed, camera).offset;
            let ratio = offset / size;
            let limit = LARGEST_OFFSET + TILT_OF_A_NORMAL / surface.width;
            assert!(ratio > 0.0 && ratio < limit, "{name}: {ratio:e}");
            if ratio > largest.0 {
                largest = (ratio, name.to_owned());
            }
            offset
        };
        for (name, surface) in surfaces() {
            for eye in eyes() {
                check(&name, &surface, eye);
            }
        }
        for matrix in [Affine3::IDENTITY, turned([1.0; 3])] {
            let eye = Eye {
                height: 1.77,
                degrees: 20.0,
                is_behind: false,
            };
            let offset = check("room", &square(10.0, matrix), eye);
            println!("offset {offset:e} on a wall of 10 units, 5 units away");
        }
        let (ratio, name) = largest;
        println!("largest offset {ratio:e} of the size, on {name}");
    }

    #[test]
    fn gpu_rays_hit_a_second_surface_close_to_the_first() {
        let context = context();
        for (name, surface) in surfaces() {
            let has_equal_scales = ["flat", "turned", "scale "];
            if !has_equal_scales.iter().any(|start| name.starts_with(start)) {
                continue;
            }
            let eye = Eye {
                height: 0.1,
                degrees: 0.0,
                is_behind: false,
            };
            let mut camera = surface.camera(eye);
            let matrix = *camera.transform.matrix();
            let target = sum(
                surface.matrix.apply_linear(surface.target),
                surface.matrix.translation,
            );
            let distance = dot(sum(matrix.translation, scaled(target, -1.0)), matrix.z_axis);
            let points = surface.points.iter();
            let size = points
                .map(|&point| {
                    let point = surface.matrix.apply_linear(point);
                    dot(point, point).sqrt()
                })
                .fold(0.0, f64::max);
            let gap = size * LARGEST_OFFSET;
            camera.clipping_range[0] = single(distance - 0.5 * gap);
            let mut above = surface.matrix;
            above.translation = sum(above.translation, scaled(matrix.z_axis, gap));
            let placed = [(surface.mesh(), surface.matrix), (surface.mesh(), above)];
            let hidden = hidden_rays(&context, &name, &placed, camera);
            let rays = f64::from(RESOLUTION[0] * RESOLUTION[1] * SAMPLES);
            assert!((hidden - rays).abs() < 0.5, "{name}: {hidden} of {rays}");
        }
    }
}
