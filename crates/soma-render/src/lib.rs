//! An extensible path tracer in Rust and Slang.
//!
//! Use this crate to describe a scene, to edit it, and to render it on a
//! graphics processing unit (GPU). The module [`scene`] holds the scene model,
//! which is the set of types that say what is rendered, and it needs no GPU.
//! The module [`gpu`] holds the connection to a GPU, [`render`] renders the
//! image, and [`output`] writes it to a file.
//!
//! The path tracer shows the light that the lamps and the surfaces of the scene
//! send to each other, where a surface is matte, glossy, a metal, or glass. The
//! debug kernel shows the shape of the scene, such as its depth or its wireframe,
//! which object each pixel belongs to, and the parameters of its materials, such
//! as the base colour. [`render::Kernel`] selects one of them.
//!
//! The crate `soma-render-usd` reads a scene from a file, and `soma-render-cli`
//! has the command-line tool, which is built on both.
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
//! The crate builds only on Linux with the GNU C library and on x86-64 Windows
//! with the Microsoft toolchain, and it cannot be cross-compiled, because these
//! are limits of its dependency `slango`. They apply to a program that uses
//! only the scene model too. The crate is tested on Linux, and its module
//! [`gpu`] with Vulkan on a GPU with ray queries.
//!
//! # Slang
//!
//! The crate compiles its shaders with Slang, which its dependency `slango`
//! builds from source and links statically. The first build in a target
//! directory takes minutes and needs `git`, `cmake`, `ninja`, a C++20 compiler,
//! Python 3, libclang, and network access. The program needs only the Vulkan
//! loader and a driver when it runs.
//!
//! Aborts of the process, instead of errors, happen when a C++ exception
//! escapes from Slang or when Slang overflows the stack, which some invalid
//! shader code of a user causes.

mod error;
pub mod gpu;
pub mod math;
pub mod node;
pub mod output;
pub mod render;
pub mod scene;
mod temporary;

pub use error::{Error, ErrorKind, Result};
pub use temporary::remove_temporary_files;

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
