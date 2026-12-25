//! Reads scenes from Universal Scene Description (USD) files.
//!
//! USD is a file format for three-dimensional scenes, in which one file can
//! combine many others. This crate reads a USD file into a
//! [`Scene`](soma_render::scene::Scene) of the crate `soma-render`. Use it to
//! render a scene from a file. A program that makes its scenes in memory needs
//! only `soma-render`.
//!
//! # Examples
//!
//! Read a scene, and print what the reader could not use:
//!
//! ```no_run
//! use soma_render_usd::{ReadOptions, read_scene};
//!
//! let outcome = read_scene("/tmp/scene.usda", &ReadOptions::default())?;
//! for diagnostic in &outcome.diagnostics {
//!     eprintln!("{diagnostic}");
//! }
//! println!("{} instances", outcome.scene.instances().len());
//! # Ok::<(), soma_render_usd::Error>(())
//! ```
//!
//! # Coverage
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
mod time;
mod walk;

pub use diagnostic::{Diagnostic, DiagnosticKind, DroppedDiagnostics, Severity, TextPosition};
pub use error::{Error, ErrorKind, Result};
pub use limits::Limits;
pub use read::{ReadOptions, ReadOutcome, Strictness, read_scene};
