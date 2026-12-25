//! Reads scenes from Universal Scene Description (USD) files.
//!
//! USD is a file format for three-dimensional scenes, in which one file can
//! combine many others. This crate reads a USD file into a
//! [`Scene`](soma_render::scene::Scene) of the crate `soma-render`. Call
//! [`read_scene`], whose documentation has an example.
//!
//! The reader covers polygon meshes, instances, materials, cameras, and the
//! usual lights. It reports valid content that it does not support as a
//! [`Diagnostic`] with the severity [`Severity::Warning`], and reads the rest of
//! the scene.
//!
//! # Features
//!
//! This crate has no Cargo features.
//!
//! # Platform support
//!
//! The reader needs only the Rust standard library and a file system. It is
//! tested on Linux.

mod camera;
mod composition;
mod convert;
mod diagnostic;
mod draw_mode;
mod error;
mod geometry;
mod instancer;
mod light;
mod limits;
mod material;
mod problem;
mod read;
mod resolver;
mod skinning;
mod text;
mod walk;

pub use diagnostic::{Diagnostic, DiagnosticKind, DroppedDiagnostics, Severity, TextPosition};
pub use error::{Error, ErrorKind, Result};
pub use limits::Limits;
pub use read::{ReadOptions, ReadOutcome, Strictness, read_scene};
