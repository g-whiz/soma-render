use super::{Channel, PassStatus, Render, RenderTarget};
use crate::gpu::{GpuContext, GpuOptions};
use crate::math::{Affine3, Vec3};
use crate::output::RenderedImage;
use crate::scene::{
    Camera, CameraId, Instance, Mesh, Object, Scene, SceneMetadata, Transform, UpAxis, Visibility,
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

pub(super) fn render(scene: &Scene, target: &RenderTarget) -> RenderedImage {
    let context = GpuContext::new(&GpuOptions::default()).unwrap();
    let mut render = Render::new(&context, scene, target).unwrap();
    while render.render_pass().unwrap() != PassStatus::Finished {}
    render.read_image().unwrap()
}

pub(super) fn layer(image: &RenderedImage, channel: Channel) -> &[[u32; 4]] {
    let mut layers = image.layers.iter();
    let layer = layers.find(|layer| layer.channel == channel);
    &layer.unwrap().pixels
}
