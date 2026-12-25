use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

use openusd::ar::{self, Asset, AssetInfo, DefaultResolver, ResolvedPath, Resolver};

use crate::limits::{Counter, LimitExceeded, Limits};

#[derive(Clone)]
pub(crate) struct Assets(Rc<Shared>);

struct Shared {
    inner: DefaultResolver,
    roots: Vec<PathBuf>,
    max_file_bytes: u64,
    opened: RefCell<Opened>,
    exceeded: Cell<Option<LimitExceeded>>,
    failures: RefCell<HashMap<String, Unopened>>,
    last_failure: RefCell<Option<Unopened>>,
}

struct Opened {
    files: HashSet<PathBuf>,
    bytes: Counter,
}

#[derive(Clone, Debug)]
pub(crate) enum Unopened {
    OutsideRoots,
    NotRegularFile,
    OverLimit(LimitExceeded),
    Unreadable(String),
}

enum Location {
    File { path: PathBuf, size: u64 },
    InPackage,
}

impl Assets {
    pub(crate) fn new(roots: Vec<PathBuf>, limits: &Limits) -> Self {
        Self(Rc::new(Shared {
            inner: DefaultResolver::new(),
            roots,
            max_file_bytes: limits.max_file_bytes,
            opened: RefCell::new(Opened {
                files: HashSet::new(),
                bytes: Counter::new("max_total_file_bytes", limits.max_total_file_bytes),
            }),
            exceeded: Cell::new(None),
            failures: RefCell::default(),
            last_failure: RefCell::default(),
        }))
    }

    pub(crate) fn check_limits(&self) -> Result<(), LimitExceeded> {
        self.0.exceeded.get().map_or(Ok(()), Err)
    }

    pub(crate) fn clear_last_failure(&self) {
        self.0.last_failure.take();
    }

    pub(crate) fn last_failure(&self) -> Option<Unopened> {
        self.0.last_failure.borrow().clone()
    }

    pub(crate) fn failure_of(&self, asset_path: &str, layer: &str) -> Option<Unopened> {
        let inner = &self.0.inner;
        let identifier = inner.create_identifier(asset_path, inner.resolve(layer).as_ref());
        let failures = self.0.failures.borrow();
        let failure = failures.get(&identifier).cloned();
        failure.or_else(|| {
            let resolved = inner.resolve(&identifier)?;
            failures.get(&*resolved.to_string_lossy()).cloned()
        })
    }

    fn admit(&self, asset_path: &str) -> Result<Option<Location>, Unopened> {
        let shared = &*self.0;
        let package = ar::split_package_relative_path_outer(asset_path);
        let file = package.as_ref().map_or(asset_path, |(file, _)| file);
        let Some(file) = shared.inner.resolve(file) else {
            return Ok(None);
        };
        let Ok(file) = file.canonicalize() else {
            return Ok(None);
        };
        if !shared.roots.iter().any(|root| file.starts_with(root)) {
            return Err(Unopened::OutsideRoots);
        }
        let Ok(metadata) = fs::metadata(&file) else {
            return Ok(None);
        };
        if !metadata.is_file() {
            return Err(Unopened::NotRegularFile);
        }
        if package.is_none() {
            return Ok(Some(Location::File {
                size: metadata.len(),
                path: file,
            }));
        }
        if let Err(error) = fs::File::open(&file) {
            return Err(Unopened::Unreadable(error.to_string()));
        }
        shared.account(&file, metadata.len())?;
        Ok(shared
            .account_nested_packages(asset_path)?
            .then_some(Location::InPackage))
    }

    fn record<T>(&self, asset_path: &str, result: Result<T, Unopened>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(failure) => {
                if let Unopened::OverLimit(exceeded) = failure {
                    self.0.exceeded.set(Some(exceeded));
                }
                self.0.last_failure.replace(Some(failure.clone()));
                let mut failures = self.0.failures.borrow_mut();
                failures.insert(asset_path.to_owned(), failure);
                None
            }
        }
    }

    fn open(&self, path: &ResolvedPath) -> Result<io::Result<Box<dyn Asset>>, Unopened> {
        let shared = &*self.0;
        let text = path.to_string_lossy();
        let location = self.admit(&text)?;
        if let Some(Location::File { path, size }) = &location {
            shared.account(path, *size)?;
        }
        if location.is_none() {
            return Ok(Err(io::ErrorKind::NotFound.into()));
        }
        let asset = match shared.inner.open_asset(path) {
            Ok(asset) => asset,
            Err(error) if error.raw_os_error().is_some() => {
                return Err(Unopened::Unreadable(error.to_string()));
            }
            Err(error) => return Ok(Err(error)),
        };
        if let (Some(Location::InPackage), Ok(size)) = (location, asset.size()) {
            shared.account(Path::new(&*text), size)?;
        }
        Ok(Ok(asset))
    }
}

impl Shared {
    fn account(&self, file: &Path, size: u64) -> Result<(), LimitExceeded> {
        Counter::new("max_file_bytes", self.max_file_bytes).add(size)?;
        let mut opened = self.opened.borrow_mut();
        if !opened.files.contains(file) {
            opened.bytes.add(size)?;
            opened.files.insert(file.to_owned());
        }
        Ok(())
    }

    fn account_nested_packages(&self, asset_path: &str) -> Result<bool, Unopened> {
        for (level, (end, _)) in asset_path.match_indices('[').enumerate().skip(1) {
            let package = format!("{}{}", &asset_path[..end], "]".repeat(level));
            let file = Path::new(&package);
            if self.opened.borrow().files.contains(file) {
                continue;
            }
            match self.inner.open_asset(&ResolvedPath::new(&package)) {
                Ok(asset) => self.account(file, asset.size().unwrap_or(u64::MAX))?,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
                Err(error) => return Err(Unopened::Unreadable(error.to_string())),
            }
        }
        Ok(true)
    }
}

impl From<LimitExceeded> for Unopened {
    fn from(exceeded: LimitExceeded) -> Self {
        Self::OverLimit(exceeded)
    }
}

impl Resolver for Assets {
    fn create_identifier(&self, asset_path: &str, anchor: Option<&ResolvedPath>) -> String {
        self.0.inner.create_identifier(asset_path, anchor)
    }

    fn resolve(&self, asset_path: &str) -> Option<ResolvedPath> {
        self.record(asset_path, self.admit(asset_path))??;
        self.0.inner.resolve(asset_path)
    }

    fn resolve_for_new_asset(&self, _asset_path: &str) -> Option<ResolvedPath> {
        None
    }

    fn open_asset(&self, resolved_path: &ResolvedPath) -> io::Result<Box<dyn Asset>> {
        let opened = self.open(resolved_path);
        self.record(&resolved_path.to_string_lossy(), opened)
            .unwrap_or_else(|| {
                Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "the reader refused the file",
                ))
            })
    }

    fn uri_schemes(&self) -> &[&str] {
        self.0.inner.uri_schemes()
    }

    fn is_context_dependent_path(&self, asset_path: &str) -> bool {
        self.0.inner.is_context_dependent_path(asset_path)
    }

    fn in_memory_identifier<'a>(&self, asset_path: &'a str) -> Cow<'a, str> {
        self.0.inner.in_memory_identifier(asset_path)
    }

    fn asset_info(&self, asset_path: &str, resolved_path: &ResolvedPath) -> AssetInfo {
        self.0.inner.asset_info(asset_path, resolved_path)
    }

    fn modification_timestamp(
        &self,
        asset_path: &str,
        resolved_path: &ResolvedPath,
    ) -> Option<SystemTime> {
        self.0
            .inner
            .modification_timestamp(asset_path, resolved_path)
    }

    fn identity(&self) -> String {
        self.0.inner.identity()
    }

    fn cache_id(&self) -> Option<u64> {
        self.0.inner.cache_id()
    }
}
