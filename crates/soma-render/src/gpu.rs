//! The graphics processing unit (GPU) that renders.
//!
//! Create one [`GpuContext`] for a program and use it for every render,
//! because creating one can take seconds. [`adapter_names`] lists the GPUs to
//! choose from, and [`GpuOptions`] says which one to use.

use std::cell::RefCell;
use std::collections::HashMap;
use std::error::Error as StdError;
use std::fmt;
use std::marker::PhantomData;

use slango::{AdapterSelection, Device, DeviceOptions, DeviceType};

use crate::{Error, ErrorKind, Result};

mod kernel;

const CREATE: &str = "create the GPU context";
const LIST: &str = "list the GPUs";

const NONE_FOUND: &str = "no GPU was found, or the driver of the GPU does not load";
const UNLISTED: &str = "the graphics library failed";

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
    ///   [`GpuOptions::adapter`], or when no GPU is found, because the machine
    ///   has none or because its driver does not load.
    /// - [`ErrorKind::GpuUnsupported`] when the GPU has no acceleration
    ///   structures or no ray queries.
    /// - [`ErrorKind::TemporaryFiles`] when the shaders cannot be written to a
    ///   temporary directory.
    /// - [`ErrorKind::GpuFailure`] when the driver finds the GPU and cannot
    ///   connect to it, or fails in another way.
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
        let support = device.ray_tracing_support();
        check_features(
            device.adapter_name(),
            [
                ("acceleration structures", support.acceleration_structures()),
                ("ray queries", support.ray_queries()),
            ],
        )?;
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
/// Returns an [`Error`] of one of these kinds:
///
/// - [`ErrorKind::NoGpu`] when no GPU is found, because the machine has none
///   or because its driver does not load. The two cases look the same here.
/// - [`ErrorKind::GpuFailure`] when the graphics library cannot list the GPUs.
pub fn adapter_names() -> Result<Vec<String>> {
    let names =
        Device::adapter_names(DeviceType::Platform).map_err(|error| listing_error(&error))?;
    require_names(names)
}

fn listing_error(error: &(dyn StdError + 'static)) -> Error {
    Error::new(ErrorKind::GpuFailure, LIST, UNLISTED).caused_by(error)
}

fn require_names(names: Vec<String>) -> Result<Vec<String>> {
    if names.is_empty() {
        return Err(Error::new(ErrorKind::NoGpu, LIST, NONE_FOUND));
    }
    Ok(names)
}

fn creation_error(adapter: Option<&str>, error: &slango::Error) -> Error {
    let (kind, detail) = if error.kind() == slango::ErrorKind::NoAdapter {
        let listed = Device::adapter_names(DeviceType::Platform).map_err(|error| chain(&error));
        no_adapter(adapter, listed.as_deref())
    } else {
        refused()
    };
    Error::new(kind, CREATE, detail).caused_by(error)
}

fn chain(error: &(dyn StdError + 'static)) -> String {
    std::iter::successors(Some(error), |&error| error.source())
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(": ")
}

fn refused() -> (ErrorKind, String) {
    (
        ErrorKind::GpuFailure,
        "the driver refused the connection".to_owned(),
    )
}

fn no_adapter(
    adapter: Option<&str>,
    listed: std::result::Result<&[String], &String>,
) -> (ErrorKind, String) {
    match (listed, adapter) {
        (Err(cause), _) => (ErrorKind::GpuFailure, format!("{UNLISTED}: {cause}")),
        (Ok([]), _) => (ErrorKind::NoGpu, NONE_FOUND.to_owned()),
        (Ok(names), Some(wanted)) if !names.iter().any(|name| name.contains(wanted)) => {
            (ErrorKind::NoGpu, format!("no GPU matches `{wanted}`"))
        }
        _ => refused(),
    }
}

fn check_features(adapter: &str, features: [(&str, bool); 2]) -> Result<()> {
    match features.iter().find(|(_, supported)| !supported) {
        None => Ok(()),
        Some((missing, _)) => Err(Error::new(
            ErrorKind::GpuUnsupported,
            CREATE,
            format!("the GPU `{adapter}` has no {missing}"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error as StdError;
    use std::io;

    use super::{chain, check_features, listing_error, no_adapter, require_names};
    use crate::ErrorKind;

    #[test]
    fn check_features_names_the_first_feature_that_the_gpu_lacks() {
        for (first, second, missing) in [
            (false, false, "first"),
            (false, true, "first"),
            (true, false, "second"),
        ] {
            let features = [("first", first), ("second", second)];
            let error = check_features("Example", features).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::GpuUnsupported);
            assert_eq!(
                error.to_string(),
                format!("cannot create the GPU context: the GPU `Example` has no {missing}")
            );
        }
        check_features("Example", [("first", true), ("second", true)]).unwrap();
    }

    #[test]
    fn require_names_rejects_an_empty_list() {
        let names = vec!["Example".to_owned()];
        assert_eq!(require_names(names.clone()).unwrap(), names);

        let empty = require_names(Vec::new()).unwrap_err();
        assert_eq!(empty.kind(), ErrorKind::NoGpu);
        assert_eq!(
            empty.to_string(),
            "cannot list the GPUs: no GPU was found, or the driver of the GPU does not load"
        );
    }

    #[test]
    fn listing_error_keeps_the_cause() {
        let failed = listing_error(&io::Error::other("no instance"));
        assert_eq!(failed.kind(), ErrorKind::GpuFailure);
        assert_eq!(
            failed.to_string(),
            "cannot list the GPUs: the graphics library failed"
        );
        assert_eq!(failed.source().unwrap().to_string(), "no instance");
    }

    #[test]
    fn chain_joins_the_text_of_every_source() {
        let error = listing_error(&io::Error::other("no instance"));
        assert_eq!(
            chain(&error),
            "cannot list the GPUs: the graphics library failed: no instance"
        );
    }

    #[test]
    fn no_adapter_blames_the_driver_only_for_a_gpu_that_is_listed() {
        const NO_GPU: &str = "no GPU was found, or the driver of the GPU does not load";
        const REFUSED: &str = "the driver refused the connection";
        const FAILED: &str = "the graphics library failed: no instance";

        let names = ["Example 4070".to_owned(), "llvmpipe".to_owned()];
        let cause = "no instance".to_owned();
        for (adapter, listed, kind, detail) in [
            (None, Err(&cause), ErrorKind::GpuFailure, FAILED),
            (Some("4070"), Err(&cause), ErrorKind::GpuFailure, FAILED),
            (None, Ok(&names[..0]), ErrorKind::NoGpu, NO_GPU),
            (Some("4070"), Ok(&names[..0]), ErrorKind::NoGpu, NO_GPU),
            (
                Some("4090"),
                Ok(&names[..]),
                ErrorKind::NoGpu,
                "no GPU matches `4090`",
            ),
            (Some("4070"), Ok(&names[..]), ErrorKind::GpuFailure, REFUSED),
            (None, Ok(&names[..]), ErrorKind::GpuFailure, REFUSED),
        ] {
            assert_eq!(
                no_adapter(adapter, listed),
                (kind, detail.to_owned()),
                "{adapter:?} {listed:?}"
            );
        }
    }

    mod gpu {
        use slang_rhi::{AdapterType, DeviceType};

        use crate::ErrorKind;
        use crate::gpu::{GpuContext, GpuOptions, adapter_names};

        #[test]
        fn gpu_new_uses_hardware_unless_software_is_allowed() {
            const ALLOW: &str = "SOMA_ALLOW_SOFTWARE_GPU";

            let context = GpuContext::new(&GpuOptions::default()).unwrap();
            let name = context.adapter_name();
            let api = if cfg!(windows) {
                DeviceType::D3d12
            } else {
                DeviceType::Vulkan
            };
            let software = slang_rhi::adapters(api)
                .unwrap()
                .iter()
                .find(|adapter| adapter.name() == name)
                .unwrap()
                .adapter_type()
                == AdapterType::Software;

            let kind = if software { "software renderer" } else { "GPU" };
            println!("the GPU tests run on the {kind} `{name}`");
            assert!(
                !software || std::env::var_os(ALLOW).is_some_and(|value| value == "1"),
                "`{name}` is a software renderer, so these tests do not cover a GPU. Set {ALLOW}=1 to accept that"
            );
        }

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
