use soma_render::gpu::{Adapter, AdapterKind, GpuOptions};
use soma_render::math::{Affine3, Rgb, Vec2, Vec3, Vec4};
use soma_render::output::RenderedImage;
use soma_render::render::{CancelToken, Channel, FilmSettings, PassStatus, RenderTarget, Warning};
use soma_render::scene::{
    Camera, CameraId, Cameras, Change, Changes, Emission, Image, Input, Instance, InstanceId,
    Instances, Interpolation, Iter, Lens, Light, LightId, LightShape, Lights, Material,
    MaterialGraph, MaterialId, MaterialSlots, Materials, Mesh, MeshBuilder, Node, Normalization,
    Object, ObjectId, Objects, OutputRef, Revision, Scene, SceneEdit, SceneMetadata, SceneTime,
    Sidedness, TimeCode, Transform, UpAxis, Value, VertexData, Visibility, Winding,
};
use soma_render::{Error, ErrorKind};

const fn assert_send_sync<T: Send + Sync>() {}

macro_rules! assert_all {
    ($($name:ty,)*) => {
        $(const _: () = assert_send_sync::<$name>();)*
    };
}

assert_all! {
    Affine3, Rgb, Vec2, Vec3, Vec4,
    Camera, CameraId, Cameras<'_>, Change, Changes, Emission, Image, Input, Instance, InstanceId,
    Instances<'_>, Interpolation, Iter<'_>, Lens, Light, LightId, LightShape, Lights<'_>, Material,
    MaterialGraph, MaterialId, MaterialSlots, Materials<'_>, Mesh, MeshBuilder, Node, Normalization,
    Object, ObjectId, Objects<'_>, OutputRef, Revision, Scene, SceneEdit<'_>, SceneMetadata,
    SceneTime, Sidedness, TimeCode, Transform, UpAxis, Value, VertexData<Vec3>, Visibility, Winding,
    Error, ErrorKind, Adapter, AdapterKind, GpuOptions,
    CancelToken, Channel, FilmSettings, PassStatus, RenderTarget, RenderedImage, Warning,
}
