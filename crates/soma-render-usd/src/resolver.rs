use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

use openusd::ar::{self, Asset, AssetInfo, DefaultResolver, ResolvedPath, Resolver};
use openusd::usdz::MAX_NESTING;

use crate::limits::{Counter, LimitExceeded, Limits};

#[derive(Clone)]
pub(crate) struct Assets(Rc<Shared>);

struct Shared {
    inner: DefaultResolver,
    roots: Vec<PathBuf>,
    max_file_bytes: u64,
    opened: RefCell<Opened>,
    exceeded: Cell<Option<LimitExceeded>>,
    last_failure: RefCell<Option<Unopened>>,
}

struct Opened {
    files: HashSet<PathBuf>,
    bytes: Counter,
}

#[derive(Debug)]
pub(crate) enum Unopened {
    Missing,
    OutsideRoots,
    NotRegularFile,
    TooManyPackages,
    OverLimit(LimitExceeded),
    Unreadable(io::Error),
}

struct Admitted {
    file: PathBuf,
    size: u64,
    is_package: bool,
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
            last_failure: RefCell::default(),
        }))
    }

    pub(crate) fn check_limits(&self) -> Result<(), LimitExceeded> {
        self.0.exceeded.get().map_or(Ok(()), Err)
    }

    pub(crate) fn take_last_failure(&self) -> Option<Unopened> {
        self.0.last_failure.take()
    }

    pub(crate) fn failure_of(&self, identifier: &str) -> Option<Unopened> {
        let failure = self.admit(identifier).err();
        if failure.is_none() && self.check_limits().is_err() {
            return self.open(&ResolvedPath::new(identifier)).err();
        }
        failure
    }

    pub(crate) fn open(&self, path: &ResolvedPath) -> Result<Box<dyn Asset>, Unopened> {
        let shared = &*self.0;
        let admitted = self.admit(&path.to_string_lossy())?;
        if !admitted.is_package {
            shared.account(&admitted.file, admitted.size)?;
        }
        let asset = shared
            .inner
            .open_asset(path)
            .map_err(Unopened::Unreadable)?;
        if admitted.is_package {
            shared.account(path, asset.size().map_err(Unopened::Unreadable)?)?;
        }
        Ok(asset)
    }

    fn admit(&self, asset_path: &str) -> Result<Admitted, Unopened> {
        if nested_package_count(asset_path) > MAX_NESTING {
            return Err(Unopened::TooManyPackages);
        }
        let shared = &*self.0;
        let package = ar::split_package_relative_path_outer(asset_path);
        let file = shared.locate(package.as_ref().map_or(asset_path, |(file, _)| file))?;
        if !shared.roots.iter().any(|root| file.starts_with(root)) {
            return Err(Unopened::OutsideRoots);
        }
        let metadata = fs::metadata(&file).map_err(unopened)?;
        if !metadata.is_file() {
            return Err(Unopened::NotRegularFile);
        }
        fs::File::open(&file).map_err(unopened)?;
        let admitted = Admitted {
            file,
            size: metadata.len(),
            is_package: package.is_some(),
        };
        if let Some((_, entry)) = package {
            shared.account(&admitted.file, admitted.size)?;
            shared.account_nested_packages(&admitted.file, entry)?;
        }
        Ok(admitted)
    }

    fn note_limit(&self, failure: &Unopened) {
        if let Unopened::OverLimit(exceeded) = failure {
            self.0.exceeded.set(Some(*exceeded));
        }
    }
}

impl Shared {
    fn locate(&self, file: &str) -> Result<PathBuf, Unopened> {
        let path = match self.inner.resolve(file) {
            Some(path) => path.to_path_buf(),
            None if Path::new(file).is_absolute() => file.into(),
            None => return Err(Unopened::Missing),
        };
        path.canonicalize().map_err(unopened)
    }

    fn account(&self, file: &Path, size: u64) -> Result<(), LimitExceeded> {
        Counter::new("max_file_bytes", self.max_file_bytes).add(size)?;
        let mut opened = self.opened.borrow_mut();
        if !opened.files.contains(file) {
            opened.bytes.add(size)?;
            opened.files.insert(file.to_owned());
        }
        Ok(())
    }

    fn account_nested_packages(&self, file: &Path, mut entry: String) -> Result<(), Unopened> {
        let mut package = file.to_string_lossy().into_owned();
        let mut level = 0;
        while let Some((nested, rest)) = ar::split_package_relative_path_outer(&entry) {
            package.truncate(package.len() - level);
            package.push('[');
            package.push_str(&nested);
            level += 1;
            package.push_str(&"]".repeat(level));
            entry = rest;
            let package = Path::new(&package);
            if self.opened.borrow().files.contains(package) {
                continue;
            }
            let Ok(asset) = self.inner.open_asset(&ResolvedPath::new(package)) else {
                return Ok(());
            };
            self.account(package, asset.size().map_err(Unopened::Unreadable)?)?;
        }
        Ok(())
    }
}

fn nested_package_count(asset_path: &str) -> usize {
    let closed = asset_path.len() - asset_path.trim_end_matches(']').len();
    let opened = asset_path.matches('[').count();
    closed.min(opened).saturating_sub(1)
}

fn unopened(error: io::Error) -> Unopened {
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Unopened::Missing,
        _ => Unopened::Unreadable(error),
    }
}

impl From<LimitExceeded> for Unopened {
    fn from(exceeded: LimitExceeded) -> Self {
        Self::OverLimit(exceeded)
    }
}

impl Resolver for Assets {
    fn create_identifier(&self, asset_path: &str, anchor: Option<&ResolvedPath>) -> String {
        let identifier = self.0.inner.create_identifier(asset_path, anchor);
        if Path::new(&identifier).is_absolute() {
            return identifier;
        }
        let Some(directory) = anchor.and_then(|anchor| anchor.parent()) else {
            return identifier;
        };
        let beside_anchor = directory.join(&identifier);
        let found = beside_anchor.canonicalize().map_err(unopened);
        if matches!(found, Err(Unopened::Unreadable(_))) {
            return beside_anchor.to_string_lossy().into_owned();
        }
        identifier
    }

    fn resolve(&self, asset_path: &str) -> Option<ResolvedPath> {
        let resolved = self.admit(asset_path).and_then(|_| {
            let resolved = self.0.inner.resolve(asset_path);
            resolved.ok_or(Unopened::Missing)
        });
        match resolved {
            Ok(resolved) => Some(resolved),
            Err(failure) => {
                self.note_limit(&failure);
                self.0.last_failure.replace(Some(failure));
                None
            }
        }
    }

    fn resolve_for_new_asset(&self, _asset_path: &str) -> Option<ResolvedPath> {
        None
    }

    fn open_asset(&self, resolved_path: &ResolvedPath) -> io::Result<Box<dyn Asset>> {
        self.open(resolved_path).map_err(|failure| {
            self.note_limit(&failure);
            match failure {
                Unopened::Missing => io::ErrorKind::NotFound.into(),
                Unopened::Unreadable(error) => error,
                Unopened::OutsideRoots
                | Unopened::NotRegularFile
                | Unopened::TooManyPackages
                | Unopened::OverLimit(_) => io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "the reader refused the file",
                ),
            }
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
