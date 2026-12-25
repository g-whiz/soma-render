//! The graphics processing unit (GPU) that renders.
//!
//! Create one [`GpuContext`] for a program and use it for every render,
//! because creating one can take seconds. [`adapters`] lists the GPUs to
//! choose from, and [`GpuOptions`] says which one to use.

use std::error::Error as StdError;
use std::fmt;
use std::marker::PhantomData;

use slang_rhi::AdapterType;
use slango::{AdapterSelection, Device, DeviceOptions, DeviceType};

use crate::{Error, ErrorKind, Result};

pub(crate) mod kernel;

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
    /// [`adapters`], or `None` for the default one. When several names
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
    adapter_kind: AdapterKind,
    kernels: kernel::KernelCache<slango::Module>,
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
            support.acceleration_structures(),
            support.ray_queries(),
        )?;
        let adapter_kind = kind_of(device.adapter_name(), &adapters()?);
        Ok(Self {
            device,
            adapter_kind,
            kernels: kernel::KernelCache::new(),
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

    /// Returns whether the GPU is hardware or a program.
    ///
    /// Use it to warn a person, because the default GPU of the system can be a
    /// software renderer when the driver of the hardware does not load.
    #[must_use]
    pub fn adapter_kind(&self) -> AdapterKind {
        self.adapter_kind
    }

    pub(crate) fn device(&self) -> &Device {
        &self.device
    }
}

impl fmt::Debug for GpuContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GpuContext")
            .field("adapter", &self.adapter_name())
            .finish_non_exhaustive()
    }
}

/// One GPU of the machine, from [`adapters`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Adapter {
    /// The name, as the driver reports it, for [`GpuOptions::adapter`].
    pub name: String,
    /// Whether the GPU is hardware or a program.
    pub kind: AdapterKind,
}

/// Whether an [`Adapter`] is hardware or a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[expect(
    clippy::exhaustive_enums,
    reason = "a GPU either is hardware or is imitated by software"
)]
pub enum AdapterKind {
    /// The GPU is hardware, or its driver does not say what it is.
    Hardware,
    /// A program imitates a GPU on the processor of the computer, which is much
    /// slower.
    Software,
}

/// Returns each GPU of the machine, in the order in which
/// [`GpuOptions::adapter`] searches them.
///
/// Use it to let a person choose a GPU. The result has at least one GPU. A
/// software implementation of a GPU is listed too, when the machine has one.
///
/// # Examples
///
/// This example needs a GPU driver, so it is compiled but not run:
///
/// ```no_run
/// for adapter in soma_render::gpu::adapters()? {
///     println!("{}: {:?}", adapter.name, adapter.kind);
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
pub fn adapters() -> Result<Vec<Adapter>> {
    let platform = if cfg!(windows) {
        slang_rhi::DeviceType::D3d12
    } else {
        slang_rhi::DeviceType::Vulkan
    };
    let listed = slang_rhi::adapters(platform).map(|adapters| {
        let describe = |adapter: &slang_rhi::Adapter| Adapter {
            name: adapter.name().to_owned(),
            kind: match adapter.adapter_type() {
                AdapterType::Software => AdapterKind::Software,
                _ => AdapterKind::Hardware,
            },
        };
        adapters.iter().map(describe).collect()
    });
    require_adapters(listed)
}

fn require_adapters<E: StdError + 'static>(
    listed: std::result::Result<Vec<Adapter>, E>,
) -> Result<Vec<Adapter>> {
    let adapters = listed
        .map_err(|error| Error::new(ErrorKind::GpuFailure, LIST, UNLISTED).caused_by(&error))?;
    if adapters.is_empty() {
        return Err(Error::new(ErrorKind::NoGpu, LIST, NONE_FOUND));
    }
    Ok(adapters)
}

fn kind_of(name: &str, adapters: &[Adapter]) -> AdapterKind {
    let is_hardware = adapters
        .iter()
        .any(|adapter| adapter.name == name && adapter.kind == AdapterKind::Hardware);
    if is_hardware {
        AdapterKind::Hardware
    } else {
        AdapterKind::Software
    }
}

fn creation_error(adapter: Option<&str>, error: &slango::Error) -> Error {
    let listed = Device::adapter_names(DeviceType::Platform).ok();
    let (kind, detail) = creation_failure(error.kind(), adapter, listed.as_deref());
    Error::new(kind, CREATE, detail).caused_by(error)
}

fn creation_failure(
    kind: slango::ErrorKind,
    adapter: Option<&str>,
    listed: Option<&[String]>,
) -> (ErrorKind, String) {
    match (kind, listed, adapter) {
        (slango::ErrorKind::NoAdapter, None, _) => (ErrorKind::GpuFailure, UNLISTED.to_owned()),
        (slango::ErrorKind::NoAdapter, Some([]), _) => (ErrorKind::NoGpu, NONE_FOUND.to_owned()),
        (slango::ErrorKind::NoAdapter, Some(names), Some(wanted))
            if !names.iter().any(|name| name.contains(wanted)) =>
        {
            (ErrorKind::NoGpu, format!("no GPU matches `{wanted}`"))
        }
        _ => (
            ErrorKind::GpuFailure,
            "the driver refused the connection".to_owned(),
        ),
    }
}

fn check_features(adapter: &str, acceleration_structures: bool, ray_queries: bool) -> Result<()> {
    let missing = if !acceleration_structures {
        "acceleration structures"
    } else if !ray_queries {
        "ray queries"
    } else {
        return Ok(());
    };
    Err(Error::new(
        ErrorKind::GpuUnsupported,
        CREATE,
        format!("the GPU `{adapter}` has no {missing}"),
    ))
}

#[cfg(test)]
mod tests {
    use std::error::Error as StdError;
    use std::io;

    use super::{
        Adapter, AdapterKind, check_features, creation_failure, kind_of, require_adapters,
    };
    use crate::ErrorKind;

    #[test]
    fn check_features_names_what_the_gpu_lacks() {
        for (acceleration_structures, ray_queries, missing) in [
            (false, false, "acceleration structures"),
            (false, true, "acceleration structures"),
            (true, false, "ray queries"),
        ] {
            let error =
                check_features("Example", acceleration_structures, ray_queries).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::GpuUnsupported);
            assert_eq!(
                error.to_string(),
                format!("cannot create the GPU context: the GPU `Example` has no {missing}")
            );
        }
        check_features("Example", true, true).unwrap();
    }

    #[test]
    fn require_adapters_tells_an_empty_list_from_a_failed_one() {
        let adapters = vec![Adapter {
            name: "Example".to_owned(),
            kind: AdapterKind::Hardware,
        }];
        assert_eq!(
            require_adapters(Ok::<_, io::Error>(adapters.clone())).unwrap(),
            adapters
        );

        let empty = require_adapters(Ok::<_, io::Error>(Vec::new())).unwrap_err();
        assert_eq!(empty.kind(), ErrorKind::NoGpu);
        assert_eq!(
            empty.to_string(),
            "cannot list the GPUs: no GPU was found, or the driver of the GPU does not load"
        );

        let failed = require_adapters(Err(io::Error::other("no instance"))).unwrap_err();
        assert_eq!(failed.kind(), ErrorKind::GpuFailure);
        assert_eq!(
            failed.to_string(),
            "cannot list the GPUs: the graphics library failed"
        );
        assert_eq!(failed.source().unwrap().to_string(), "no instance");
    }

    #[test]
    fn kind_of_takes_an_adapter_for_hardware_only_when_the_list_says_so() {
        let adapters = [
            ("Example", AdapterKind::Hardware),
            ("llvmpipe", AdapterKind::Software),
        ]
        .map(|(name, kind)| Adapter {
            name: name.to_owned(),
            kind,
        });
        for (name, kind) in [
            ("Example", AdapterKind::Hardware),
            ("llvmpipe", AdapterKind::Software),
            ("other", AdapterKind::Software),
        ] {
            assert_eq!(kind_of(name, &adapters), kind, "{name}");
        }
    }

    #[test]
    fn creation_failure_blames_the_driver_only_for_a_gpu_that_is_listed() {
        const NO_GPU: &str = "no GPU was found, or the driver of the GPU does not load";
        const REFUSED: &str = "the driver refused the connection";
        const FAILED: &str = "the graphics library failed";

        let names = ["Example 4070".to_owned(), "llvmpipe".to_owned()];
        let no_adapter = slango::ErrorKind::NoAdapter;
        let request = slango::ErrorKind::DeviceRequest;
        for (error, adapter, listed, kind, detail) in [
            (no_adapter, None, None, ErrorKind::GpuFailure, FAILED),
            (
                no_adapter,
                Some("4070"),
                None,
                ErrorKind::GpuFailure,
                FAILED,
            ),
            (
                no_adapter,
                None,
                Some(&names[..0]),
                ErrorKind::NoGpu,
                NO_GPU,
            ),
            (
                no_adapter,
                Some("4070"),
                Some(&names[..0]),
                ErrorKind::NoGpu,
                NO_GPU,
            ),
            (
                no_adapter,
                Some("4090"),
                Some(&names[..]),
                ErrorKind::NoGpu,
                "no GPU matches `4090`",
            ),
            (
                no_adapter,
                Some("4070"),
                Some(&names[..]),
                ErrorKind::GpuFailure,
                REFUSED,
            ),
            (
                no_adapter,
                None,
                Some(&names[..]),
                ErrorKind::GpuFailure,
                REFUSED,
            ),
            (
                request,
                None,
                Some(&names[..]),
                ErrorKind::GpuFailure,
                REFUSED,
            ),
        ] {
            assert_eq!(
                creation_failure(error, adapter, listed),
                (kind, detail.to_owned()),
                "{error:?} {adapter:?} {listed:?}"
            );
        }
    }

    mod gpu {
        use crate::ErrorKind;
        use crate::gpu::{AdapterKind, GpuContext, GpuOptions, adapters};

        #[test]
        fn gpu_new_uses_hardware_unless_software_is_allowed() {
            const ALLOW: &str = "SOMA_ALLOW_SOFTWARE_GPU";

            let context = GpuContext::new(&GpuOptions::default()).unwrap();
            let name = context.adapter_name();
            let software = context.adapter_kind() == AdapterKind::Software;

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
            let listed = adapters().unwrap();
            assert!(listed.iter().any(|adapter| adapter.name == name), "{name}");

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
