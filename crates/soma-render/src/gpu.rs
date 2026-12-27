//! The graphics processing unit (GPU) that renders.
//!
//! Create one [`GpuContext`] for a program and use it for every render,
//! because creating one can take seconds. [`adapters`] lists the GPUs to
//! choose from, and [`GpuOptions`] says which one to use.

use std::cell::RefCell;
use std::collections::HashMap;
use std::error::Error as StdError;
use std::fmt;
use std::marker::PhantomData;

use slang_rhi::AdapterType;
use slango::{AdapterSelection, Device, DeviceOptions, DeviceType, RayTracingSupport};

use crate::{Error, ErrorKind, Result};

pub(crate) mod kernel;

const CREATE: &str = "create the GPU context";
const LIST: &str = "list the GPUs";

pub(crate) struct Feature {
    name: &'static str,
    is_supported: fn(RayTracingSupport) -> bool,
    pub(crate) capability: Option<&'static str>,
}

pub(crate) const REQUIRED: [Feature; 2] = [
    Feature {
        name: "acceleration structures",
        is_supported: RayTracingSupport::acceleration_structures,
        capability: None,
    },
    Feature {
        name: "ray queries",
        is_supported: RayTracingSupport::ray_queries,
        capability: Some("spvRayQueryKHR"),
    },
];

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
            REQUIRED.map(|feature| (feature.name, (feature.is_supported)(support))),
        )?;
        let adapter_kind = kind_of(device.adapter_name(), &adapters()?);
        Ok(Self {
            device,
            adapter_kind,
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
    let listed = slang_rhi::adapters(platform).map_err(|error| listing_error(&error))?;
    let describe = |adapter: &slang_rhi::Adapter| Adapter {
        name: adapter.name().to_owned(),
        kind: kind_from(adapter.adapter_type()),
    };
    require_adapters(listed.iter().map(describe).collect())
}

fn kind_from(adapter_type: AdapterType) -> AdapterKind {
    match adapter_type {
        AdapterType::Software => AdapterKind::Software,
        _ => AdapterKind::Hardware,
    }
}

fn listing_error(error: &(dyn StdError + 'static)) -> Error {
    Error::new(ErrorKind::GpuFailure, LIST, UNLISTED).caused_by(error)
}

fn require_adapters(adapters: Vec<Adapter>) -> Result<Vec<Adapter>> {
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

    use slang_rhi::AdapterType;

    use super::{
        Adapter, AdapterKind, chain, check_features, kind_from, kind_of, listing_error, no_adapter,
        require_adapters,
    };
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
    fn require_adapters_rejects_an_empty_list() {
        let adapters = vec![Adapter {
            name: "Example".to_owned(),
            kind: AdapterKind::Hardware,
        }];
        assert_eq!(require_adapters(adapters.clone()).unwrap(), adapters);

        let empty = require_adapters(Vec::new()).unwrap_err();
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
    fn kind_from_marks_the_software_type_only() {
        for (adapter_type, kind) in [
            (AdapterType::Software, AdapterKind::Software),
            (AdapterType::Discrete, AdapterKind::Hardware),
            (AdapterType::Integrated, AdapterKind::Hardware),
            (AdapterType::Unknown, AdapterKind::Hardware),
        ] {
            assert_eq!(kind_from(adapter_type), kind, "{adapter_type:?}");
        }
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
