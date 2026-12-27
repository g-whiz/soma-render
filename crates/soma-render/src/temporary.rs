use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

static LIST: Mutex<List> = Mutex::new(List::new());

struct List {
    paths: BTreeSet<PathBuf>,
    is_closed: bool,
}

impl List {
    const fn new() -> Self {
        Self {
            paths: BTreeSet::new(),
            is_closed: false,
        }
    }

    fn create<T>(
        &mut self,
        create: impl FnOnce() -> io::Result<T>,
        path: impl FnOnce(&T) -> &Path,
    ) -> io::Result<(T, PathBuf)> {
        if self.is_closed {
            return Err(io::Error::other(
                "the temporary files of the process were removed, so it creates no more",
            ));
        }
        let item = create()?;
        let path = std::path::absolute(path(&item))?;
        self.paths.insert(path.clone());
        Ok((item, path))
    }

    fn close(&mut self) {
        self.is_closed = true;
        self.remove(|_| true);
    }

    fn remove(&mut self, is_wanted: impl Fn(&Path) -> bool) {
        for path in self.paths.extract_if(.., |path| is_wanted(path)) {
            let is_directory = path.symlink_metadata().is_ok_and(|it| it.is_dir());
            #[expect(
                let_underscore_drop,
                clippy::let_underscore_must_use,
                reason = "the process is about to end, and the caller cannot act on the failure"
            )]
            let _ = if is_directory {
                std::fs::remove_dir_all(path)
            } else {
                std::fs::remove_file(path)
            };
        }
    }
}

fn list() -> MutexGuard<'static, List> {
    LIST.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Removes the temporary files of the renderer before the process ends at once.
///
/// The renderer removes its temporary files itself, but not when the process
/// ends without running destructors, such as by [`std::process::exit`] or in the
/// thread that handles a signal. Call this function just before that.
///
/// The renderer creates no temporary file afterwards. A render or a write that
/// another thread has started can therefore fail, and so does every later call
/// that needs such a file, such as [`GpuContext::new`](crate::gpu::GpuContext::new)
/// or [`write_exr`](crate::output::write_exr). A finished output file always stays.
///
/// The function removes only files and directories that this process created. It
/// ignores what it cannot remove. It waits for a file that another thread is
/// creating, so it can wait without a limit when a file system does not answer.
///
/// # Examples
///
/// This example ends the process, so it is compiled but not run:
///
/// ```no_run
/// soma_render::remove_temporary_files();
/// std::process::exit(130);
/// ```
pub fn remove_temporary_files() {
    list().close();
}

#[cfg(test)]
pub(crate) fn remove_listed_in(directory: &Path) {
    list().remove(|path| path.starts_with(directory));
}

#[derive(Debug)]
pub(crate) struct Listing {
    path: PathBuf,
}

impl Listing {
    pub(crate) fn create<T>(
        create: impl FnOnce() -> io::Result<T>,
        path: impl FnOnce(&T) -> &Path,
    ) -> io::Result<(T, Self)> {
        let (item, path) = list().create(create, path)?;
        Ok((item, Self { path }))
    }
}

impl Drop for Listing {
    fn drop(&mut self) {
        list().paths.remove(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use tempfile::{NamedTempFile, TempDir};

    use super::{List, Listing, list, remove_listed_in};

    #[test]
    fn only_listed_paths_are_removed() {
        let parent = tempfile::tempdir().unwrap();
        let file = || NamedTempFile::new_in(parent.path());
        let (listed, _file) = Listing::create(file, NamedTempFile::path).unwrap();
        let directory = || {
            let directory = tempfile::tempdir_in(parent.path())?;
            std::fs::write(directory.path().join("inside"), "text")?;
            Ok(directory)
        };
        let (full, _directory) = Listing::create(directory, TempDir::path).unwrap();
        let (kept, listing) = Listing::create(file, NamedTempFile::path).unwrap();
        drop(listing);
        let finished = parent.path().join("image");
        let (renamed, _renamed) = Listing::create(file, NamedTempFile::path).unwrap();
        renamed.persist(&finished).unwrap();

        remove_listed_in(parent.path());

        assert!(!listed.path().exists() && !full.path().exists());
        assert!(kept.path().exists() && finished.exists());
    }

    #[test]
    fn a_path_leaves_the_list_with_its_item() {
        let parent = tempfile::tempdir().unwrap();
        let is_listed = || {
            list()
                .paths
                .iter()
                .any(|path| path.starts_with(parent.path()))
        };
        let create = || tempfile::tempdir_in(parent.path());
        let created = Listing::create(create, TempDir::path).unwrap();
        assert!(is_listed());
        drop(created);
        assert!(!is_listed());
        let failed = || Err::<TempDir, _>(io::Error::other("it failed"));
        assert!(Listing::create(failed, TempDir::path).is_err());
        assert!(!is_listed());
    }

    #[test]
    fn a_closed_list_has_removed_its_files_and_creates_no_more() {
        let parent = tempfile::tempdir().unwrap();
        let file = || NamedTempFile::new_in(parent.path());
        let mut list = List::new();
        let (item, _) = list.create(file, NamedTempFile::path).unwrap();
        list.close();
        assert!(!item.path().exists() && list.paths.is_empty());
        let refused = list.create(
            || -> io::Result<NamedTempFile> { panic!("a file was created") },
            NamedTempFile::path,
        );
        assert!(refused.is_err());
    }
}
