use std::collections::BTreeMap;

use soma_render::math::{Affine3, Rgb, Vec3};
use soma_render::scene::{
    Camera, Emission, Instance, Light, LightShape, Material, MaterialGraph, MaterialId, Mesh, Node,
    Normalization, Object, ObjectId, OutputRef, Scene, SceneMetadata, Transform, UpAxis,
    Visibility,
};

pub(crate) fn metadata() -> SceneMetadata {
    SceneMetadata {
        up_axis: UpAxis::Y,
        metres_per_unit: 1.0,
        time_codes_per_second: 24.0,
        time_range: None,
    }
}

pub(crate) fn scene() -> Scene {
    Scene::new(metadata()).unwrap()
}

pub(crate) fn mesh(slot_count: u32, height: f32) -> Mesh {
    let point = |x, y| Vec3 { x, y, z: height };
    let points = vec![point(0.0, 0.0), point(1.0, 0.0), point(0.0, 1.0)];
    Mesh::builder(points, vec![3], vec![0, 1, 2])
        .face_materials(slot_count, vec![0])
        .build()
        .unwrap()
}

pub(crate) fn object(materials: Vec<Option<MaterialId>>) -> Object {
    let slot_count = u32::try_from(materials.len()).unwrap();
    Object {
        name: "object".into(),
        mesh: mesh(slot_count, 0.0),
        materials,
    }
}

pub(crate) fn transform(offset: f64) -> Transform {
    Transform::new(Affine3 {
        translation: [offset, 0.0, 0.0],
        ..Affine3::IDENTITY
    })
    .unwrap()
}

pub(crate) fn instance(object: ObjectId) -> Instance {
    Instance {
        name: "instance".into(),
        element: None,
        object,
        transform: transform(0.0),
        visibility: Visibility::Visible,
    }
}

pub(crate) fn material(name: &str) -> Material {
    let surface = Node {
        name: "surface".into(),
        definition: "ND_open_pbr_surface_surfaceshader".into(),
        inputs: BTreeMap::new(),
    };
    let output = OutputRef {
        node: 0,
        output: "out".into(),
    };
    Material {
        name: name.into(),
        graph: MaterialGraph::new(vec![surface], output).unwrap(),
    }
}

pub(crate) fn light(scale: f32) -> Light {
    Light {
        name: "light".into(),
        transform: transform(0.0),
        shape: LightShape::Sphere { radius: 1.0 },
        emission: Emission {
            color: Rgb {
                r: 1.0,
                g: 1.0,
                b: 1.0,
            },
            scale,
            temperature_kelvin: None,
            normalization: Normalization::None,
        },
    }
}

pub(crate) fn camera(focal_length: f32) -> Camera {
    Camera {
        name: "camera".into(),
        transform: transform(0.0),
        focal_length,
        aperture: [1.0, 1.0],
        aperture_offset: [0.0, 0.0],
        clipping_range: [0.1, 100.0],
        lens: None,
    }
}
