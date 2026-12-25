use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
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
    last_refusal: Cell<Option<Refusal>>,
}

struct Opened {
    files: HashSet<PathBuf>,
    bytes: Counter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    OutsideRoots,
    NotRegularFile,
}

impl Refusal {
    pub(crate) fn reason(self) -> &'static str {
        match self {
            Self::OutsideRoots => {
                "the file is outside the asset roots, and the option asset_roots can add its directory"
            }
            Self::NotRegularFile => "the path does not lead to a regular file",
        }
    }
}

enum Refused {
    Missing,
    Rule(Refusal),
    Limit(LimitExceeded),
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
            last_refusal: Cell::new(None),
        }))
    }

    pub(crate) fn check_limits(&self) -> Result<(), LimitExceeded> {
        self.0.exceeded.get().map_or(Ok(()), Err)
    }

    pub(crate) fn clear_last_refusal(&self) {
        self.0.last_refusal.set(None);
    }

    pub(crate) fn last_refusal(&self) -> Option<Refusal> {
        self.0.last_refusal.get()
    }

    pub(crate) fn refusal_of(&self, asset_path: &str, layer: &str) -> Option<Refusal> {
        let anchor = self.resolve(layer);
        let identifier = ar::create_identifier(self, asset_path, anchor.as_ref());
        match self.admit(&identifier) {
            Err(Refused::Rule(refusal)) => Some(refusal),
            Ok(_) | Err(Refused::Missing | Refused::Limit(_)) => None,
        }
    }

    fn admit(&self, asset_path: &str) -> Result<PathBuf, Refused> {
        let shared = &*self.0;
        let package = ar::split_package_relative_path_outer(asset_path)
            .map_or(Cow::Borrowed(asset_path), |(package, _)| package.into());
        let file = shared.inner.resolve(&package).ok_or(Refused::Missing)?;
        let file = file.canonicalize().map_err(|_error| Refused::Missing)?;
        if !shared.roots.iter().any(|root| file.starts_with(root)) {
            return Err(Refused::Rule(Refusal::OutsideRoots));
        }
        let metadata = fs::metadata(&file).map_err(|_error| Refused::Missing)?;
        if !metadata.is_file() {
            return Err(Refused::Rule(Refusal::NotRegularFile));
        }
        shared
            .account(&file, metadata.len())
            .map_err(Refused::Limit)?;
        Ok(file)
    }

    fn is_admitted(&self, asset_path: &str) -> bool {
        match self.admit(asset_path) {
            Ok(_) => true,
            Err(Refused::Missing) => false,
            Err(Refused::Rule(refusal)) => {
                self.0.last_refusal.set(Some(refusal));
                false
            }
            Err(Refused::Limit(exceeded)) => {
                self.0.exceeded.set(Some(exceeded));
                false
            }
        }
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
}

impl Resolver for Assets {
    fn create_identifier(&self, asset_path: &str, anchor: Option<&ResolvedPath>) -> String {
        self.0.inner.create_identifier(asset_path, anchor)
    }

    fn resolve(&self, asset_path: &str) -> Option<ResolvedPath> {
        if self.is_admitted(asset_path) {
            self.0.inner.resolve(asset_path)
        } else {
            None
        }
    }

    fn resolve_for_new_asset(&self, _asset_path: &str) -> Option<ResolvedPath> {
        None
    }

    fn open_asset(&self, resolved_path: &ResolvedPath) -> io::Result<Box<dyn Asset>> {
        if self.is_admitted(&resolved_path.to_string_lossy()) {
            self.0.inner.open_asset(resolved_path)
        } else {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the reader refused the file",
            ))
        }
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
