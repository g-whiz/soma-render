//! The scene model, which describes what is rendered.
//!
//! A [`Scene`] holds objects, instances, materials, lights, and cameras. An
//! [`Object`] is a [`Mesh`] with its materials, and an [`Instance`] places an
//! object in the world. Every change goes through a [`SceneEdit`] from
//! [`Scene::edit`], and [`SceneEdit::commit`] returns the [`Changes`], so a
//! renderer can update only what differs.
//!
//! Every type here is owned data that can move between threads, except
//! [`SceneEdit`] and the iterators, which borrow the scene. Large arrays are
//! shared through [`Arc`](std::sync::Arc), so a clone does not copy them.
//!
//! Every value is checked before it enters a scene. Code that receives a
//! [`Scene`] can rely on the conditions that the documentation of each type
//! states.

mod camera;
mod change;
pub(crate) mod check;
mod edit;
mod id;
mod light;
mod material;
mod mesh;
mod metadata;
mod model;
mod object;
mod staged;
mod table;
mod time;
mod transform;

pub use camera::{Camera, Lens};
pub use change::{Change, Changes, Iter, Revision};
pub use edit::SceneEdit;
pub use id::{CameraId, InstanceId, LightId, MaterialId, ObjectId};
pub use light::{Emission, Light, LightShape, Normalization};
pub use material::{Image, Input, Material, MaterialGraph, Node, OutputRef, Value};
pub use mesh::{Interpolation, MaterialSlots, Mesh, MeshBuilder, Sidedness, VertexData, Winding};
pub use metadata::{SceneMetadata, UpAxis};
pub use model::{Cameras, Instances, Lights, Materials, Objects, Scene};
pub use object::{Instance, Object, Visibility};
pub use time::{SceneTime, TimeCode};
pub use transform::Transform;
