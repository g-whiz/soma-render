use std::collections::BTreeMap;
use std::io::Cursor;

use exr::prelude::WritableImage as _;

use super::upload::{Demand, Memory};
use super::{
    CancelToken, Channel, ColorMode, FilmSettings, PassStatus, Render, RenderTarget,
    WavelengthCount,
};
use crate::gpu::{GpuContext, GpuOptions};
use crate::math::{Affine3, Rgb, Vec3};
use crate::node::NodeLibrary;
use crate::output::RenderedImage;
use crate::scene::{
    Camera, CameraId, Image, Input, Instance, Material, MaterialGraph, Mesh, Node, Object,
    OutputRef, Scene, SceneMetadata, Transform, UpAxis, Visibility,
};

pub(super) fn camera() -> Camera {
    Camera {
        name: "camera".into(),
        transform: Transform::new(Affine3::IDENTITY).unwrap(),
        focal_length: 1.0,
        aperture: [1.0, 1.0],
        aperture_offset: [0.0, 0.0],
        clipping_range: [0.0, 1.0e6],
        lens: None,
    }
}

pub(super) fn spectral(wavelengths: u32) -> ColorMode {
    ColorMode::Spectral {
        wavelengths: WavelengthCount::new(wavelengths).unwrap(),
    }
}

pub(super) fn color_modes() -> [ColorMode; 3] {
    [ColorMode::Rgb, spectral(4), spectral(5)]
}

pub(super) fn at(translation: [f64; 3]) -> Affine3 {
    Affine3 {
        translation,
        ..Affine3::IDENTITY
    }
}

pub(super) fn mesh(points: &[[f32; 3]], triangles: &[[u32; 3]]) -> Mesh {
    let points = points.iter().map(|&[x, y, z]| Vec3 { x, y, z }).collect();
    let counts = vec![3; triangles.len()];
    Mesh::builder(points, counts, triangles.as_flattened().to_vec())
        .build()
        .unwrap()
}

pub(super) fn cube(place: impl Fn([f64; 3]) -> [f32; 3]) -> Mesh {
    let corner = |index: u32| place([1, 2, 4].map(|bit| if index & bit == 0 { -0.5 } else { 0.5 }));
    let points: Vec<_> = (0..8).map(corner).collect();
    let walls = [
        [0, 1, 3, 2],
        [4, 6, 7, 5],
        [0, 4, 5, 1],
        [2, 3, 7, 6],
        [0, 2, 6, 4],
        [1, 5, 7, 3],
    ];
    let triangles: Vec<_> = walls
        .iter()
        .flat_map(|&[a, b, c, d]| [[a, b, c], [a, c, d]])
        .collect();
    mesh(&points, &triangles)
}

pub(super) fn triangle() -> Mesh {
    mesh(
        &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        &[[0, 1, 2]],
    )
}

pub(super) fn scene(placed: &[(Mesh, Affine3)], camera: Camera) -> (Scene, CameraId) {
    scene_in_units(1.0, placed, camera)
}

pub(super) fn scene_in_units(
    metres_per_unit: f64,
    placed: &[(Mesh, Affine3)],
    camera: Camera,
) -> (Scene, CameraId) {
    let mut scene = Scene::new(SceneMetadata {
        up_axis: UpAxis::Y,
        metres_per_unit,
        time_codes_per_second: 24.0,
        time_range: None,
    })
    .unwrap();
    let mut edit = scene.edit();
    for (mesh, matrix) in placed {
        let object = edit
            .add_object(Object {
                name: "object".into(),
                mesh: mesh.clone(),
                materials: vec![None],
            })
            .unwrap();
        edit.add_instance(Instance {
            name: "instance".into(),
            element: None,
            object,
            transform: Transform::new(*matrix).unwrap(),
            visibility: Visibility::Visible,
        })
        .unwrap();
    }
    let camera = edit.add_camera(camera).unwrap();
    edit.commit().unwrap();
    (scene, camera)
}

pub(super) fn sky_image(
    [width, height]: [usize; 2],
    color: impl Fn(usize, usize) -> Rgb + Sync,
) -> Image {
    let mut bytes = Cursor::new(Vec::new());
    exr::prelude::Image::from_channels(
        (width, height),
        exr::prelude::SpecificChannels::rgb(|place: exr::prelude::Vec2<usize>| {
            let Rgb { r, g, b } = color(place.0, place.1);
            (r, g, b)
        }),
    )
    .write()
    .non_parallel()
    .to_buffered(&mut bytes)
    .unwrap();
    Image {
        name: "sky".into(),
        bytes: bytes.into_inner().into(),
    }
}

pub(super) struct SkyReference<F> {
    pub(super) size: [usize; 2],
    pub(super) color: F,
}

impl<F: Fn(usize, usize) -> Rgb + Sync> SkyReference<F> {
    pub(super) fn image(&self) -> Image {
        sky_image(self.size, &self.color)
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap,
        clippy::cast_precision_loss,
        reason = "the sizes of the images in the tests are small numbers"
    )]
    pub(super) fn at(&self, [x, y, z]: [f64; 3]) -> [f64; 3] {
        use std::f64::consts::PI;

        let [width, height] = self.size;
        let from_centre = x.atan2(z) / (2.0 * PI);
        let across = (0.5 - from_centre) * width as f64 - 0.5;
        let down = x.hypot(z).atan2(y) / PI * height as f64 - 0.5;
        let mut sum = [0.0; 3];
        for [row, column] in [[0, 0], [0, 1], [1, 0], [1, 1]] {
            let row = down.floor() + f64::from(row);
            let column = across.floor() + f64::from(column);
            let weight = (1.0 - (down - row).abs()) * (1.0 - (across - column).abs());
            let row = row.clamp(0.0, height as f64 - 1.0) as usize;
            let column = (column as i64).rem_euclid(width as i64) as usize;
            let Rgb { r, g, b } = (self.color)(column, row);
            for (sum, value) in sum.iter_mut().zip([r, g, b]) {
                *sum += weight * f64::from(value);
            }
        }
        sum
    }

    pub(super) fn integral(&self, weight: impl Fn([f64; 3]) -> f64) -> [f64; 3] {
        use std::f64::consts::PI;

        const ROWS: u32 = 320;
        let step = PI / f64::from(ROWS);
        let mut sum = [0.0; 3];
        for row in 0..ROWS {
            let (sine, up) = ((f64::from(row) + 0.5) * step).sin_cos();
            let area = 2.0 * step * sine * (0.5 * step).sin();
            for column in 0..2 * ROWS {
                let (x, z) = ((f64::from(column) + 0.5) * step).sin_cos();
                let direction = [sine * x, up, sine * z];
                let share = area * weight(direction);
                if share != 0.0 {
                    for (sum, value) in sum.iter_mut().zip(self.at(direction)) {
                        *sum += share * value;
                    }
                }
            }
        }
        sum
    }
}

pub(super) fn context() -> GpuContext {
    GpuContext::new(&GpuOptions::default()).unwrap()
}

pub(super) fn memory(context: &GpuContext) -> Memory<'_> {
    Memory {
        device: context.device(),
        film: FilmSettings::default(),
        demand: Demand {
            geometry: 0,
            domes: 0,
            film: 0,
        },
    }
}

pub(super) fn render(scene: &Scene, target: &RenderTarget) -> RenderedImage {
    render_on(&context(), scene, target)
}

pub(super) fn render_on(
    context: &GpuContext,
    scene: &Scene,
    target: &RenderTarget,
) -> RenderedImage {
    let mut render = Render::new(context, scene, target, &NodeLibrary::new()).unwrap();
    while render.render_pass(&CancelToken::new()).unwrap() != PassStatus::Finished {}
    render.read_image().unwrap()
}

pub(super) fn layer(image: &RenderedImage, channel: Channel) -> &[[u32; 4]] {
    let mut layers = image.layers.iter();
    let layer = layers.find(|layer| layer.channel == channel);
    &layer.unwrap().pixels
}

pub(super) fn node(name: &str, definition: &str, inputs: &[(&str, Input)]) -> Node {
    let inputs = inputs
        .iter()
        .map(|(name, input)| ((*name).into(), input.clone()))
        .collect::<BTreeMap<_, _>>();
    Node {
        name: name.into(),
        definition: definition.into(),
        inputs,
    }
}

pub(super) fn connection(node: usize, output: &str) -> Input {
    Input::Connection(OutputRef {
        node,
        output: output.into(),
    })
}

pub(super) fn material(name: &str, nodes: Vec<Node>, output: &str) -> Material {
    let surface = OutputRef {
        node: 0,
        output: output.into(),
    };
    Material {
        name: name.into(),
        graph: MaterialGraph::new(nodes, surface).unwrap(),
    }
}
