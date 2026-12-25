//! The graphics processing unit (GPU) that renders.
//!
//! Create one [`GpuContext`] for a program and use it for every render,
//! because creating one can take seconds. [`adapter_names`] lists the GPUs to
//! choose from, and [`GpuOptions`] says which one to use.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;

use slango::{AdapterSelection, Device, DeviceOptions, DeviceType, RayTracingSupport};

use crate::{Error, ErrorKind, Result};

mod kernel;

const CREATE: &str = "create the GPU context";
const LIST: &str = "list the GPUs";

/// The options with which [`GpuContext::new`] chooses a GPU.
///
/// Start from [`GpuOptions::default`], which chooses the default GPU of the
/// system, and set the fields that matter.
///
/// # Examples
///
/// See the example of [`GpuContext`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct GpuOptions {
    /// A part of the name of the GPU to use, in the same case as in
    /// [`adapter_names`], or `None` for the default one. When several names
    /// contain it, the first one is used.
    pub adapter: Option<String>,
}

/// A connection to one GPU, with the shaders that it has loaded.
///
/// A context is neither [`Send`] nor [`Sync`], because the graphics library
/// below it keeps the objects of a GPU on one thread. A program that has to
/// stay responsive creates the context on a worker thread and uses it there.
///
/// This program does not compile, because a context is not `Send`:
///
/// ```compile_fail,E0277
/// fn assert_send<T: Send>() {}
/// assert_send::<soma_render::gpu::GpuContext>();
/// ```
///
/// This program does not compile either, because a context is not `Sync`:
///
/// ```compile_fail,E0277
/// fn assert_sync<T: Sync>() {}
/// assert_sync::<soma_render::gpu::GpuContext>();
/// ```
///
/// # Examples
///
/// This example needs a GPU driver, so it is compiled but not run:
///
/// ```no_run
/// use soma_render::gpu::{GpuContext, GpuOptions};
///
/// let mut options = GpuOptions::default();
/// options.adapter = Some("NVIDIA".into());
/// let context = GpuContext::new(&options)?;
/// println!("rendering on {}", context.adapter_name());
/// # Ok::<(), soma_render::Error>(())
/// ```
pub struct GpuContext {
    device: Device,
    kernels: RefCell<HashMap<String, kernel::Loaded>>,
    files: kernel::ShaderFiles,
    thread_bound: PhantomData<*const ()>,
}

impl GpuContext {
    /// Connects to the GPU that `options` selects.
    ///
    /// Call it once and keep the result, because it can take seconds.
    ///
    /// # Examples
    ///
    /// See the example of [`GpuContext`].
    ///
    /// # Errors
    ///
    /// Returns an [`Error`] of one of these kinds:
    ///
    /// - [`ErrorKind::NoGpu`] when no name of a GPU contains
    ///   [`GpuOptions::adapter`], or when the machine has no GPU with a
    ///   driver.
    /// - [`ErrorKind::GpuUnsupported`] when the GPU has no acceleration
    ///   structures or no ray queries.
    /// - [`ErrorKind::TemporaryFiles`] when the shaders cannot be written to a
    ///   temporary directory.
    /// - [`ErrorKind::GpuFailure`] when the driver fails in another way.
    pub fn new(options: &GpuOptions) -> Result<Self> {
        let files = kernel::ShaderFiles::new()?;
        let adapter = options
            .adapter
            .clone()
            .map_or(AdapterSelection::Default, AdapterSelection::Name);
        let device_options = DeviceOptions::default()
            .with_adapter(adapter)
            .with_search_path(files.directory());
        let device = Device::new(&device_options)
            .map_err(|error| creation_error(options.adapter.as_deref(), &error))?;
        if let Some(feature) = missing_feature(device.ray_tracing_support()) {
            return Err(Error::new(
                ErrorKind::GpuUnsupported,
                CREATE,
                format!("the GPU `{}` has no {feature}", device.adapter_name()),
            ));
        }
        Ok(Self {
            device,
            kernels: RefCell::default(),
            files,
            thread_bound: PhantomData,
        })
    }

    /// Returns the name of the GPU, as its driver reports it.
    ///
    /// # Examples
    ///
    /// See the example of [`GpuContext`].
    #[must_use]
    pub fn adapter_name(&self) -> &str {
        self.device.adapter_name()
    }
}

impl fmt::Debug for GpuContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GpuContext")
            .field("adapter", &self.adapter_name())
            .finish_non_exhaustive()
    }
}

/// Returns the name of each GPU of the machine, in the order in which
/// [`GpuOptions::adapter`] searches them.
///
/// Use it to let a person choose a GPU. The result has at least one name. A
/// software implementation of a GPU is listed too, when the machine has one.
///
/// # Examples
///
/// This example needs a GPU driver, so it is compiled but not run:
///
/// ```no_run
/// for name in soma_render::gpu::adapter_names()? {
///     println!("{name}");
/// }
/// # Ok::<(), soma_render::Error>(())
/// ```
///
/// # Errors
///
/// Returns an [`Error`] of the kind [`ErrorKind::NoGpu`] when the machine has
/// no GPU with a driver.
pub fn adapter_names() -> Result<Vec<String>> {
    let none = || Error::new(ErrorKind::NoGpu, LIST, "no GPU with a driver was found");
    let names =
        Device::adapter_names(DeviceType::Platform).map_err(|error| none().caused_by(&error))?;
    if names.is_empty() {
        return Err(none());
    }
    Ok(names)
}

fn creation_error(adapter: Option<&str>, error: &slango::Error) -> Error {
    let (kind, detail) = match (error.kind(), adapter) {
        (slango::ErrorKind::NoAdapter, Some(name)) => {
            (ErrorKind::NoGpu, format!("no GPU matches `{name}`"))
        }
        (slango::ErrorKind::NoAdapter, None) => (
            ErrorKind::NoGpu,
            "no GPU with a driver was found".to_owned(),
        ),
        _ => (
            ErrorKind::GpuFailure,
            "the driver refused the connection".to_owned(),
        ),
    };
    Error::new(kind, CREATE, detail).caused_by(error)
}

fn missing_feature(support: RayTracingSupport) -> Option<&'static str> {
    if !support.acceleration_structures() {
        Some("acceleration structures")
    } else if !support.ray_queries() {
        Some("ray queries")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use slango::RayTracingSupport;

    use super::missing_feature;

    #[test]
    fn missing_feature_names_what_a_gpu_without_ray_tracing_lacks() {
        assert_eq!(
            missing_feature(RayTracingSupport::default()),
            Some("acceleration structures")
        );
    }

    mod gpu {
        use crate::ErrorKind;
        use crate::gpu::{GpuContext, GpuOptions, adapter_names};

        #[test]
        fn gpu_new_uses_the_adapter_with_a_matching_name() {
            let default = GpuContext::new(&GpuOptions::default()).unwrap();
            let name = default.adapter_name().to_owned();
            assert!(adapter_names().unwrap().contains(&name), "{name}");

            let options = GpuOptions {
                adapter: Some(name.clone()),
            };
            assert_eq!(GpuContext::new(&options).unwrap().adapter_name(), name);
        }

        #[test]
        fn gpu_new_rejects_a_name_that_no_adapter_has() {
            let options = GpuOptions {
                adapter: Some("no such adapter".into()),
            };
            let error = GpuContext::new(&options).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::NoGpu);
        }
    }
}
