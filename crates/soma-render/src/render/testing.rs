use std::collections::BTreeMap;

use super::upload::{Demand, Memory};
use super::{
    CancelToken, Channel, ColorMode, FilmSettings, PassStatus, Render, RenderTarget,
    WavelengthCount,
};
use crate::gpu::{GpuContext, GpuOptions};
use crate::math::{Affine3, Vec3};
use crate::node::NodeLibrary;
use crate::output::RenderedImage;
use crate::scene::{
    Camera, CameraId, Input, Instance, Material, MaterialGraph, Mesh, Node, Object, OutputRef,
    Scene, SceneMetadata, Transform, UpAxis, Visibility,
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
    let mut scene = Scene::new(SceneMetadata {
        up_axis: UpAxis::Y,
        metres_per_unit: 1.0,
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

pub(super) fn context() -> GpuContext {
    GpuContext::new(&GpuOptions::default()).unwrap()
}

pub(super) fn memory(context: &GpuContext) -> Memory<'_> {
    Memory {
        device: context.device(),
        film: FilmSettings::default(),
        demand: Demand {
            geometry_bytes: 0,
            film_bytes: 0,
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
