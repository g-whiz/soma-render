pub(super) mod gpu {
    use std::collections::{BTreeMap, HashSet};
    use std::num::NonZeroU32;

    use crate::math::{Affine3, Rgb, Vec2, Vec3, cross, dot};
    use crate::output::RenderedImage;
    use crate::render::ray_caster::{Expected, HEIGHT, Surface, WIDTH, cast, length, minus};
    use crate::render::testing::{
        at, camera, connection, layer, material, mesh, node, render, scene,
    };
    use crate::render::{Channel, Region, RenderTarget, Values, View};
    use crate::scene::{
        Camera, CameraId, Input, Instance, Interpolation, Material, MaterialId, MaterialSlots,
        Mesh, Object, Scene, Transform, Value, VertexData, Visibility,
    };

    const TURNING_MARGIN: f64 = 1.0e-3;
    const SQUARE_MARGIN: f64 = 1.0e-3;

    pub(in crate::render) struct Placed {
        pub(in crate::render) mesh: Mesh,
        pub(in crate::render) matrix: Affine3,
        materials: Vec<u32>,
        object: u32,
        instance: u32,
    }

    fn debug_channels() -> Vec<Channel> {
        let has_kernel = |channel: &Channel| channel.shader_value().is_some();
        Channel::ALL.iter().copied().filter(has_kernel).collect()
    }

    fn target(camera: CameraId) -> RenderTarget {
        let mut target = RenderTarget::new(camera);
        target.film.resolution = [WIDTH, HEIGHT].map(|side| NonZeroU32::new(side).unwrap());
        target.kernel = View::Channel(Channel::Depth).into();
        target.aovs = debug_channels();
        target
    }

    fn tolerance(channel: Channel) -> f64 {
        match channel {
            Channel::NormalGeometric | Channel::NormalTangent | Channel::Tangent => 2.0e-6,
            Channel::Position => 1.0e-5,
            Channel::Depth | Channel::Uv => 3.0e-5,
            Channel::NormalSmooth | Channel::NormalShading | Channel::Barycentrics => 1.5e-4,
            Channel::BaseColor
            | Channel::Emission
            | Channel::Roughness
            | Channel::Metallic
            | Channel::Ior
            | Channel::Opacity => 1.0e-6,
            Channel::Facing
            | Channel::Material
            | Channel::Object
            | Channel::Instance
            | Channel::Primitive
            | Channel::Invalid
            | Channel::Samples
            | Channel::Variance => 0.0,
        }
    }

    fn sum(vectors: [[f64; 3]; 3], weights: [f64; 3]) -> [f64; 3] {
        [0, 1, 2].map(|axis| {
            let terms = vectors.iter().zip(weights);
            terms.map(|(vector, weight)| vector[axis] * weight).sum()
        })
    }

    fn unit(vector: [f64; 3]) -> [f64; 3] {
        let length = length(vector);
        if length == 0.0 {
            return vector;
        }
        vector.map(|component| component / length)
    }

    fn turned(vector: [f64; 3], is_turned: bool) -> [f64; 3] {
        vector.map(|component| if is_turned { -component } else { component })
    }

    fn at_vertices<T: Copy>(data: &VertexData<T>, triangle: usize, corners: [usize; 3]) -> [T; 3] {
        match data {
            VertexData::PerPoint(values) => corners.map(|point| values[point]),
            VertexData::PerCorner(values) => [0, 1, 2].map(|corner| values[3 * triangle + corner]),
        }
    }

    fn normal_in_world(matrix: &Affine3, normal: [f64; 3]) -> [f64; 3] {
        let Affine3 {
            x_axis: x,
            y_axis: y,
            z_axis: z,
            ..
        } = *matrix;
        let areas = [cross(y, z), cross(z, x), cross(x, y)];
        turned(unit(sum(areas, normal)), dot(x, areas[0]) < 0.0)
    }

    fn tangent_and_uv(
        placed: &Placed,
        triangle: usize,
        corners: [usize; 3],
        weights: [f64; 3],
    ) -> ([f64; 3], [f64; 3]) {
        let Some(uvs) = placed.mesh.uvs() else {
            return ([0.0; 3], [0.0; 3]);
        };
        let uvs =
            at_vertices(uvs, triangle, corners).map(|uv| [f64::from(uv.x), f64::from(uv.y), 0.0]);
        let points = corners.map(|point| {
            placed
                .matrix
                .apply_linear(placed.mesh.points()[point].to_f64())
        });
        let [right, up] = [1, 2].map(|corner| minus(uvs[corner], uvs[0]));
        let determinant = right[0] * up[1] - up[0] * right[1];
        let tangent = if determinant == 0.0 {
            [0.0; 3]
        } else {
            let along = [up[1] / determinant, -right[1] / determinant];
            let edges = [
                minus(points[1], points[0]),
                minus(points[2], points[0]),
                [0.0; 3],
            ];
            unit(sum(edges, [along[0], along[1], 0.0]))
        };
        (tangent, sum(uvs, weights))
    }

    fn smooth_normal(
        placed: &Placed,
        surface: &Surface,
        corners: [usize; 3],
        weights: [f64; 3],
    ) -> [f64; 3] {
        let Some(normals) = placed.mesh.normals() else {
            return surface.normal;
        };
        let normals = at_vertices(normals, surface.triangle, corners).map(Vec3::to_f64);
        let normal = sum(normals, weights);
        if length(normal) == 0.0 {
            return surface.normal;
        }
        normal_in_world(&placed.matrix, normal)
    }

    pub(in crate::render) struct ExpectedValues {
        measured: Vec<(Channel, [f64; 3])>,
        pub(in crate::render) shading: Option<[f64; 3]>,
        uses_geometric_normal: bool,
        pub(in crate::render) base_color: Option<[f64; 3]>,
        pub(in crate::render) identifiers: Vec<(Channel, u32)>,
    }

    struct ExpectedMaterial {
        base_color: Option<[f64; 3]>,
        emission: [f64; 3],
        roughness: f64,
        metallic: f64,
        ior: f64,
        opacity: f64,
    }

    fn checker([u, v, _]: [f64; 3]) -> Option<[f64; 3]> {
        let position = [5.0 * u - 0.3, 3.0 * v - 0.15];
        let is_certain = position.iter().all(|position| {
            let inside = position - position.floor();
            (SQUARE_MARGIN..=1.0 - SQUARE_MARGIN).contains(&inside)
        });
        let parity = (position[0].floor() + position[1].floor()).rem_euclid(2.0);
        is_certain.then_some(if parity > 0.5 {
            [0.9, 0.1, 0.3]
        } else {
            [0.05, 0.6, 0.2]
        })
    }

    fn expected_material(material: u32, uv: [f64; 3]) -> ExpectedMaterial {
        match material {
            0 => ExpectedMaterial {
                base_color: Some([0.8; 3]),
                emission: [0.0; 3],
                roughness: 0.3,
                metallic: 0.0,
                ior: 1.5,
                opacity: 1.0,
            },
            2 => ExpectedMaterial {
                base_color: Some([0.4, 0.2, 0.1]),
                emission: [2.0, 1.0, 4.0],
                roughness: 0.35,
                metallic: 0.6,
                ior: 1.8,
                opacity: 0.25,
            },
            3 => ExpectedMaterial {
                base_color: checker(uv),
                emission: [0.1, 0.2, 0.3],
                roughness: 0.7,
                metallic: 0.0,
                ior: 1.5,
                opacity: 0.9,
            },
            other => panic!("no surface has the material {other}"),
        }
    }

    fn color(r: f32, g: f32, b: f32) -> Input {
        Input::Value(Value::Color(Rgb { r, g, b }))
    }

    fn number(value: f32) -> Input {
        Input::Value(Value::Float(value))
    }

    fn constant_material(name: &str) -> Material {
        let inputs = [
            ("base_weight", number(0.5)),
            ("base_color", color(0.8, 0.4, 0.2)),
            ("base_metalness", number(0.6)),
            ("specular_roughness", number(0.35)),
            ("specular_ior", number(1.8)),
            ("emission_luminance", number(4.0)),
            ("emission_color", color(0.5, 0.25, 1.0)),
            ("geometry_opacity", number(0.25)),
        ];
        let definition = "ND_open_pbr_surface_surfaceshader";
        material(name, vec![node("surface", definition, &inputs)], "out")
    }

    fn checkered_material(name: &str) -> Material {
        let pair = |x, y| Input::Value(Value::Vec2(Vec2 { x, y }));
        let surface = [
            ("diffuseColor", connection(1, "out")),
            ("emissiveColor", color(0.1, 0.2, 0.3)),
            ("roughness", number(0.7)),
            ("opacity", number(0.9)),
        ];
        let checker = [
            ("color1", color(0.9, 0.1, 0.3)),
            ("color2", color(0.05, 0.6, 0.2)),
            ("uvtiling", pair(5.0, 3.0)),
            ("uvoffset", pair(0.3, 0.15)),
        ];
        let nodes = vec![
            node("surface", "UsdPreviewSurface", &surface),
            node("checker", "ND_checkerboard_color3", &checker),
        ];
        material(name, nodes, "surface")
    }

    pub(in crate::render) fn expected_values(
        placed: &[Placed],
        surface: &Surface,
        eye: [f64; 3],
    ) -> ExpectedValues {
        let hit = &placed[surface.instance];
        let corners =
            hit.mesh.triangles()[surface.triangle].map(|index| usize::try_from(index).unwrap());
        let [second, third] = surface.barycentrics;
        let weights = [1.0 - second - third, second, third];
        let (tangent, uv) = tangent_and_uv(hit, surface.triangle, corners, weights);
        let smooth = smooth_normal(hit, surface, corners, weights);

        let ray = unit(surface.position);
        let is_back = dot(ray, surface.normal) > 0.0;
        let facing = turned(surface.normal, is_back);
        let side = dot(smooth, facing);
        let shading = turned(smooth, side < 0.0);
        let towards_ray = dot(shading, ray);
        let is_certain = side.abs() > TURNING_MARGIN && towards_ray.abs() > TURNING_MARGIN;
        let uses_geometric_normal = towards_ray >= 0.0;

        let slot = match hit.mesh.material_slots() {
            MaterialSlots::Single => 0,
            MaterialSlots::PerTriangle { count: _, slots } => {
                usize::try_from(slots[surface.triangle]).unwrap()
            }
        };
        let material = expected_material(hit.materials[slot], uv);
        ExpectedValues {
            measured: vec![
                (Channel::Emission, material.emission),
                (Channel::Roughness, [material.roughness, 0.0, 0.0]),
                (Channel::Metallic, [material.metallic, 0.0, 0.0]),
                (Channel::Ior, [material.ior, 0.0, 0.0]),
                (Channel::Opacity, [material.opacity, 0.0, 0.0]),
                (Channel::Depth, [surface.depth, 0.0, 0.0]),
                (Channel::NormalGeometric, surface.normal),
                (Channel::NormalSmooth, smooth),
                (Channel::NormalTangent, [0.0, 0.0, 1.0]),
                (
                    Channel::Position,
                    [0, 1, 2].map(|axis| surface.position[axis] + eye[axis]),
                ),
                (Channel::Tangent, tangent),
                (Channel::Uv, uv),
                (Channel::Barycentrics, [second, third, 0.0]),
            ],
            shading: is_certain.then_some(if uses_geometric_normal {
                facing
            } else {
                shading
            }),
            uses_geometric_normal,
            base_color: material.base_color,
            identifiers: vec![
                (Channel::Facing, if is_back { 2 } else { 1 }),
                (Channel::Material, hit.materials[slot]),
                (Channel::Object, hit.object),
                (Channel::Instance, hit.instance),
                (
                    Channel::Primitive,
                    hit.mesh.source_faces()[surface.triangle] + 1,
                ),
            ],
        }
    }

    fn vectors(values: &[[f32; 3]]) -> Vec<Vec3> {
        values.iter().map(|&[x, y, z]| Vec3 { x, y, z }).collect()
    }

    fn pairs(values: &[[f32; 2]]) -> Vec<Vec2> {
        values.iter().map(|&[x, y]| Vec2 { x, y }).collect()
    }

    fn cube() -> Mesh {
        let points = [
            [-1.0, -1.0, -1.0],
            [1.0, -1.0, -1.0],
            [1.0, 1.0, -1.0],
            [-1.0, 1.0, -1.0],
            [-1.0, -1.0, 1.0],
            [1.0, -1.0, 1.0],
            [1.0, 1.0, 1.0],
            [-1.0, 1.0, 1.0],
        ];
        let faces = [
            [0, 3, 2, 1],
            [4, 5, 6, 7],
            [0, 1, 5, 4],
            [2, 3, 7, 6],
            [1, 2, 6, 5],
            [0, 4, 7, 3],
        ];
        let mut normals = points;
        normals[6] = [3.0, 0.5, 2.0];
        let corners = [[0.1, 0.2], [0.9, 0.4], [1.5, 1.25], [-0.25, 0.75]];
        let uvs: Vec<[f32; 2]> = (0_u8..6)
            .flat_map(|face| {
                corners.map(|[u, v]| {
                    let is_mirrored = face % 2 == 1;
                    [f32::from(face) + if is_mirrored { -u } else { u }, v]
                })
            })
            .collect();
        Mesh::builder(vectors(&points), vec![4; 6], faces.as_flattened().to_vec())
            .normals(Interpolation::PerPoint, vectors(&normals))
            .uvs(Interpolation::PerCorner, pairs(&uvs))
            .face_materials(3, vec![0, 1, 2, 0, 1, 2])
            .build()
            .unwrap()
    }

    fn sheet() -> crate::scene::MeshBuilder {
        let points = [
            [-1.0, -1.0, 0.0],
            [1.0, -1.0, 0.0],
            [1.0, 1.0, 0.0],
            [-1.0, 1.0, 0.0],
        ];
        Mesh::builder(vectors(&points), vec![3, 3], vec![0, 1, 2, 0, 2, 3])
    }

    fn many_kinds_of_meshes() -> Vec<(Mesh, Affine3, Vec<Option<usize>>)> {
        let sheared = |x_scale: f64, translation| Affine3 {
            x_axis: [0.8 * x_scale, 0.6 * x_scale, 0.1],
            y_axis: [-0.45, 0.6, 0.15],
            z_axis: [0.1, -0.2, 0.7],
            translation,
        };
        let from_behind = |matrix: Affine3| Affine3 {
            z_axis: matrix.z_axis.map(|component| -component),
            ..matrix
        };
        let cube = cube();
        let plain = sheet()
            .uvs(
                Interpolation::PerPoint,
                pairs(&[[0.0, 0.0], [0.0, 2.0], [-3.0, 2.5], [-3.0, 0.0]]),
            )
            .build()
            .unwrap();
        let bent = sheet()
            .normals(
                Interpolation::PerCorner,
                vectors(&[
                    [6.0, 0.0, 0.1],
                    [-6.0, 0.0, 0.1],
                    [0.0, 6.0, 0.1],
                    [0.3, 0.0, -1.0],
                    [0.0, 0.2, -2.0],
                    [0.1, 0.1, -0.5],
                ]),
            )
            .face_materials(2, vec![1, 0])
            .build()
            .unwrap();
        let degenerate = sheet()
            .normals(Interpolation::Constant, vectors(&[[0.0; 3]]))
            .uvs(
                Interpolation::PerPoint,
                pairs(&[[0.0, 0.0], [1.0, 1.0], [2.0, 2.0], [3.0, 3.0]]),
            )
            .build()
            .unwrap();
        vec![
            (
                cube.clone(),
                sheared(-0.9, [-1.8, 0.8, -6.0]),
                vec![Some(1), None, Some(2)],
            ),
            (
                cube,
                sheared(0.5, [0.0, 0.9, -5.0]),
                vec![Some(2), Some(1), None],
            ),
            (plain.clone(), sheared(0.7, [1.8, 0.9, -5.0]), vec![Some(1)]),
            (
                plain,
                from_behind(sheared(0.7, [-1.7, -0.9, -5.0])),
                vec![None],
            ),
            (
                bent,
                from_behind(sheared(-0.9, [0.1, -1.0, -5.0])),
                vec![Some(2), Some(1)],
            ),
            (degenerate, sheared(0.6, [1.9, -1.0, -5.0]), vec![Some(1)]),
        ]
    }

    pub(in crate::render) fn scene_with_gaps_in_the_identifiers(
        camera: Camera,
    ) -> (Scene, CameraId, Vec<Placed>) {
        let eye = camera.transform.matrix().translation;
        let (mut scene, id) = scene(&[], camera);
        let mut edit = scene.edit();
        let materials: Vec<MaterialId> = [
            constant_material("removed"),
            constant_material("one"),
            checkered_material("two"),
        ]
        .into_iter()
        .map(|material| edit.add_material(material).unwrap())
        .collect();
        edit.remove_material(materials[0]).unwrap();
        let removed = Object {
            name: "removed".into(),
            mesh: sheet().build().unwrap(),
            materials: vec![None],
        };
        let removed = edit.add_object(removed).unwrap();
        edit.remove_object(removed).unwrap();

        let mut placed = Vec::new();
        for (mesh, mut matrix, slots) in many_kinds_of_meshes() {
            matrix.translation = [0, 1, 2].map(|axis| matrix.translation[axis] + eye[axis]);
            let materials: Vec<Option<MaterialId>> = slots
                .iter()
                .map(|slot| slot.map(|slot| materials[slot]))
                .collect();
            let object = Object {
                name: "object".into(),
                mesh: mesh.clone(),
                materials: materials.clone(),
            };
            let object = edit.add_object(object).unwrap();
            let mut instance = Instance {
                name: "instance".into(),
                element: None,
                object,
                transform: Transform::new(matrix).unwrap(),
                visibility: Visibility::Hidden,
            };
            edit.add_instance(instance.clone()).unwrap();
            instance.visibility = Visibility::Visible;
            let instance = edit.add_instance(instance).unwrap();
            placed.push(Placed {
                mesh,
                matrix,
                materials: materials
                    .iter()
                    .map(|id| id.map_or(0, |id| id.get().get()))
                    .collect(),
                object: object.get().get(),
                instance: instance.get().get(),
            });
        }
        edit.commit().unwrap();
        (scene, id, placed)
    }

    pub(in crate::render) fn camera_away_from_the_origin() -> Camera {
        Camera {
            transform: Transform::new(at([12.5, -7.25, 30.0])).unwrap(),
            aperture: [1.2, 0.8],
            ..camera()
        }
    }

    #[derive(Default)]
    struct Seen {
        hits: usize,
        misses: usize,
        geometric_normals: usize,
        base_colors: HashSet<[u32; 4]>,
        identifiers: HashSet<(Channel, u32)>,
        largest_errors: BTreeMap<&'static str, f64>,
    }

    impl Seen {
        fn check(
            &mut self,
            channel: Channel,
            found: [u32; 4],
            expected: [f64; 3],
            place: [u32; 2],
        ) {
            let [x, y, z, _] = found;
            let found = [x, y, z].map(|bits| f64::from(f32::from_bits(bits)));
            let error = length(minus(found, expected)) / length(expected).max(1.0);
            assert!(
                error <= tolerance(channel),
                "{channel} at {place:?}: {found:?}, not {expected:?}"
            );
            let largest = self.largest_errors.entry(channel.name()).or_default();
            *largest = largest.max(error);
        }

        fn compare(&mut self, image: &RenderedImage, placed: &[Placed], camera: &Camera) {
            let surfaces: Vec<(Mesh, Affine3)> = placed
                .iter()
                .map(|it| (it.mesh.clone(), it.matrix))
                .collect();
            let eye = camera.transform.matrix().translation;
            let pixels = (0..HEIGHT).flat_map(|row| (0..WIDTH).map(move |column| [column, row]));
            for (index, place) in pixels.enumerate() {
                let found = |channel| layer(image, channel)[index];
                let surface = match cast(&surfaces, camera, place[0], place[1]) {
                    Expected::Uncertain => continue,
                    Expected::Nothing => {
                        self.misses += 1;
                        for channel in debug_channels() {
                            let depth = if channel == Channel::Depth {
                                f32::INFINITY
                            } else {
                                0.0
                            };
                            assert_eq!(found(channel), [depth.to_bits(), 0, 0, 0], "{channel}");
                        }
                        continue;
                    }
                    Expected::Surface(surface) => surface,
                };
                self.hits += 1;
                let expected = expected_values(placed, &surface, eye);
                for (channel, value) in expected.measured {
                    self.check(channel, found(channel), value, place);
                }
                if let Some(color) = expected.base_color {
                    let channel = Channel::BaseColor;
                    self.check(channel, found(channel), color, place);
                    self.base_colors.insert(found(channel));
                }
                if let Some(shading) = expected.shading {
                    let channel = Channel::NormalShading;
                    self.check(channel, found(channel), shading, place);
                    self.geometric_normals += usize::from(expected.uses_geometric_normal);
                }
                for (channel, value) in expected.identifiers {
                    assert_eq!(found(channel), [value, 0, 0, 0], "{channel} at {place:?}");
                    self.identifiers.insert((channel, value));
                }
            }
        }
    }

    #[test]
    fn gpu_channels_match_a_ray_caster_for_every_kind_of_mesh_and_instance() {
        let camera = camera_away_from_the_origin();
        let (scene, id, placed) = scene_with_gaps_in_the_identifiers(camera.clone());
        let mut seen = Seen::default();
        seen.compare(&render(&scene, &target(id)), &placed, &camera);

        println!(
            "{} hits, {} misses, {} geometric normals, largest errors: {:?}",
            seen.hits, seen.misses, seen.geometric_normals, seen.largest_errors
        );
        assert!(seen.hits > 1500 && seen.misses > 500 && seen.geometric_normals > 20);
        assert_eq!(seen.base_colors.len(), 4);
        let values = |wanted: Channel| {
            let identifiers = seen.identifiers.iter();
            let mut values: Vec<u32> = identifiers
                .filter(|(channel, _)| *channel == wanted)
                .map(|&(_, value)| value)
                .collect();
            values.sort_unstable();
            values
        };
        assert_eq!(values(Channel::Facing), [1, 2]);
        assert_eq!(values(Channel::Material), [0, 2, 3]);
        assert_eq!(values(Channel::Object), [2, 3, 4, 5, 6, 7]);
        assert_eq!(values(Channel::Instance), [2, 4, 6, 8, 10, 12]);
        assert!(values(Channel::Primitive).len() > 3);
    }

    #[test]
    fn gpu_normal_tangent_is_the_z_axis_on_a_triangle_without_a_normal() {
        let far = 1.0e6;
        let narrow = mesh(
            &[
                [-far, -far, 0.0],
                [far + 0.0625, far - 0.0625, 0.0],
                [far - 0.0625, far + 0.0625, 0.0],
            ],
            &[[0, 1, 2]],
        );
        let (scene, id) = scene(&[(narrow, at([0.0, 0.0, -4.0]))], camera());
        let image = render(&scene, &target(id));
        let normals = layer(&image, Channel::NormalGeometric).iter();
        let hits: Vec<_> = normals
            .zip(layer(&image, Channel::NormalTangent))
            .zip(layer(&image, Channel::Facing))
            .filter(|(_, facing)| facing[0] != 0)
            .map(|(normals, _)| normals)
            .collect();
        assert!(hits.len() > 10, "{}", hits.len());
        for (geometric, tangent) in hits {
            assert_eq!(geometric, &[0; 4]);
            assert_eq!(tangent, &[0, 0, 1.0_f32.to_bits(), 0]);
        }
    }

    #[test]
    fn gpu_render_of_a_region_has_the_pixels_of_the_whole_image() {
        let (scene, id, _) = scene_with_gaps_in_the_identifiers(camera_away_from_the_origin());
        let whole = render(&scene, &target(id));
        let region = Region {
            offset: [13, 21],
            size: [37, 18].map(|side| NonZeroU32::new(side).unwrap()),
        };
        let mut target = target(id);
        target.film.region = Some(region);
        let part = render(&scene, &target);

        assert_eq!(part.resolution, whole.resolution);
        assert_eq!(part.region, region);
        for channel in debug_channels() {
            let rows = layer(&whole, channel).chunks_exact(usize::try_from(WIDTH).unwrap());
            let cut: Vec<[u32; 4]> = rows
                .skip(21)
                .take(18)
                .flat_map(|row| &row[13..13 + 37])
                .copied()
                .collect();
            assert_eq!(layer(&part, channel), cut, "{channel}");
            assert!(channel.values() != Values::Identifier || cut.iter().any(|&[id, ..]| id != 0));
        }
    }
}
