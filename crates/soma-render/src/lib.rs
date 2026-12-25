//! An extensible path tracer in Rust and Slang.
//!
//! Use this crate to describe a scene and to edit it. The crate holds the
//! scene model, which is the set of types that say what is rendered. It needs
//! no graphics processing unit (GPU).
//!
//! This example builds a scene with one triangle and places it in the world:
//!
//! ```
//! use soma_render::math::{Affine3, Vec3};
//! use soma_render::scene::{
//!     Instance, Mesh, Object, Scene, SceneMetadata, Transform, UpAxis, Visibility,
//! };
//!
//! let mut scene = Scene::new(SceneMetadata {
//!     up_axis: UpAxis::Y,
//!     metres_per_unit: 1.0,
//!     time_codes_per_second: 24.0,
//!     time_range: None,
//! })?;
//!
//! let points = vec![
//!     Vec3 { x: 0.0, y: 0.0, z: 0.0 },
//!     Vec3 { x: 1.0, y: 0.0, z: 0.0 },
//!     Vec3 { x: 0.0, y: 1.0, z: 0.0 },
//! ];
//! let mesh = Mesh::builder(points, vec![3], vec![0, 1, 2]).build()?;
//!
//! let mut edit = scene.edit();
//! let object = edit.add_object(Object {
//!     name: "/World/Triangle".into(),
//!     mesh,
//!     materials: vec![None],
//! })?;
//! edit.add_instance(Instance {
//!     name: "/World/Triangle".into(),
//!     element: None,
//!     object,
//!     transform: Transform::new(Affine3::IDENTITY)?,
//!     visibility: Visibility::Visible,
//! })?;
//! let changes = edit.commit()?;
//!
//! assert_eq!(changes.iter().len(), 2);
//! assert_eq!(scene.instances().len(), 1);
//! # Ok::<(), soma_render::Error>(())
//! ```
//!
//! # Features
//!
//! This crate has no Cargo features.
//!
//! # Platform support
//!
//! The scene model behaves the same on every platform with the Rust standard
//! library.

mod error;
pub mod math;
mod render;
pub mod scene;

pub use error::{Error, ErrorKind, Result};

/// The version of this crate, in Semantic Versioning form.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::VERSION;

    #[test]
    fn version_starts_with_three_numeric_components() {
        let core = VERSION.split(['-', '+']).next().unwrap();
        let components: Vec<&str> = core.split('.').collect();

        assert_eq!(components.len(), 3, "{VERSION}");
        for component in components {
            assert!(component.parse::<u64>().is_ok(), "{VERSION}");
        }
    }
}
