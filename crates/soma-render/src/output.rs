//! Writing a rendered image to a file.
//!
//! [`Render::read_image`](crate::render::Render::read_image) returns a
//! [`RenderedImage`], and [`write_exr`] writes it to an EXR file, which
//! holds floating-point numbers. [`check_output_path`] finds a path that cannot
//! be written before the time for a render is spent.

use std::fmt;
use std::fs::{File, Metadata, OpenOptions, Permissions};
use std::io::{self, BufWriter, Write as _};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use exr::block::lines::LineRefMut;
use exr::image::write::samples::{SamplesWriter, WritableSamples};
use exr::math::RoundingMode;
use exr::meta::attribute::{LevelMode, SampleType};
use exr::meta::header::Header;
use exr::prelude::{AnyChannel, AnyChannels, Encoding, Image, LayerAttributes, WritableImage as _};
use tempfile::NamedTempFile;

use crate::render::Channel;
use crate::scene::check::to_index;
use crate::{Error, ErrorKind, Result, VERSION};

const WRITE: &str = "write the image";

/// An image in the memory of the computer, with the channels that the
/// [`RenderTarget`](crate::render::RenderTarget) named.
///
/// It needs no GPU, and it can move to another thread.
#[derive(Clone, PartialEq, Eq)]
pub struct RenderedImage {
    pub(crate) resolution: [NonZeroU32; 2],
    pub(crate) layers: Vec<Layer>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Layer {
    pub(crate) channel: Channel,
    pub(crate) pixels: Vec<[u32; 4]>,
}

impl RenderedImage {
    /// Returns the width and the height in pixels.
    #[must_use]
    pub fn resolution(&self) -> [NonZeroU32; 2] {
        self.resolution
    }
}

impl fmt::Debug for RenderedImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { resolution, layers } = self;
        let channels: Vec<Channel> = layers.iter().map(|layer| layer.channel).collect();
        f.debug_struct("RenderedImage")
            .field("resolution", resolution)
            .field("channels", &channels)
            .finish_non_exhaustive()
    }
}

/// Writes an image to an EXR file without a loss of precision.
///
/// EXR is the format of `OpenEXR`, which holds floating-point numbers, and most
/// programs for visual effects read it.
///
/// The file has one part, in which each component of a [`Channel`] is a channel
/// of 32-bit floating-point numbers, such as `depth.Z` or `normal-geometric.X`.
/// An existing file is replaced only after everything was written, so it stays
/// as it was when the call fails. When the path is a symbolic link, the file
/// that it names is replaced, and the link stays.
///
/// # Examples
///
/// See the example of [`Render`](crate::render::Render).
///
/// # Errors
///
/// Returns [`ErrorKind::Output`] when the directory does not take a new file,
/// when the file cannot be written completely, when its access permissions
/// cannot be set, or when the path names a directory or a symbolic link to a
/// file that does not exist, or does not end in a file name.
///
/// # Platform support
///
/// On Unix, the new file has the read, write, and execute permissions of the
/// file that it replaces. When its group differs from that of the old file,
/// the group gets no access. Access control lists are not copied. On other
/// platforms, the new file has the default permissions.
pub fn write_exr(path: impl AsRef<Path>, image: &RenderedImage) -> Result<()> {
    write_whole(path.as_ref(), |file| write_layers(file, image))
}

/// Checks that [`write_exr`] can create a file at a path.
///
/// Call this before a long render. It creates a temporary file in the directory
/// of the path and removes it again, and it leaves an existing file as it is.
/// [`write_exr`] can still fail later, for example when the disk is full or
/// when the system does not let the user replace the existing file.
///
/// # Examples
///
/// ```
/// use soma_render::ErrorKind;
/// use soma_render::output::check_output_path;
///
/// let directory = std::env::temp_dir();
/// assert!(check_output_path(directory.join("image.exr")).is_ok());
///
/// let error = check_output_path(&directory).map_err(|error| error.kind());
/// assert_eq!(error, Err(ErrorKind::Output));
/// ```
///
/// # Errors
///
/// Returns [`ErrorKind::Output`] when the directory does not take a new file,
/// when the access permissions of the existing file cannot be given to a new
/// one, or when the path names a directory or a symbolic link to a file that
/// does not exist, or does not end in a file name.
pub fn check_output_path(path: impl AsRef<Path>) -> Result<()> {
    let path = path.as_ref();
    Replacement::new(path)
        .and_then(|replacement| replacement.take_permissions())
        .map_err(|error| failure(path, &error))
}

fn write_layers(file: &File, image: &RenderedImage) -> exr::error::UnitResult {
    let [width, height] = image.resolution.map(|side| to_index(side.get()));
    let channels = image
        .layers
        .iter()
        .flat_map(|layer| {
            let components = layer.channel.components().iter().enumerate();
            components.map(move |(index, component)| {
                let samples = Component {
                    pixels: &layer.pixels,
                    width,
                    index,
                };
                let name = format!("{}.{component}", layer.channel);
                AnyChannel::new(name.as_str(), samples)
            })
        })
        .collect();
    let attributes = LayerAttributes {
        software_name: Some(format!("Soma Render {VERSION}").as_str().into()),
        ..LayerAttributes::default()
    };
    let layer = exr::image::Layer::new(
        (width, height),
        attributes,
        Encoding::SMALL_LOSSLESS,
        AnyChannels::sort(channels),
    );
    let mut writer = BufWriter::new(file);
    Image::from_layer(layer).write().to_buffered(&mut writer)?;
    writer.flush()?;
    Ok(())
}

#[derive(Clone, Copy)]
struct Component<'image> {
    pixels: &'image [[u32; 4]],
    width: usize,
    index: usize,
}

impl<'image> WritableSamples<'_> for Component<'image> {
    type Writer = Component<'image>;

    fn sample_type(&self) -> SampleType {
        SampleType::F32
    }

    fn infer_level_modes(&self) -> (LevelMode, RoundingMode) {
        (LevelMode::Singular, RoundingMode::Down)
    }

    fn create_samples_writer(&self, _header: &Header) -> Self::Writer {
        *self
    }
}

impl SamplesWriter for Component<'_> {
    fn extract_line(&self, line: LineRefMut<'_>) {
        let start = line.location.position.y() * self.width + line.location.position.x();
        let pixels = &self.pixels[start..start + line.location.sample_count];
        #[expect(
            clippy::expect_used,
            reason = "the encoder sizes the line for its samples, and the trait returns no error"
        )]
        line.write_samples(|column| f32::from_bits(pixels[column][self.index]))
            .expect("internal error: a line has room for its samples");
    }
}

fn write_whole<E: std::error::Error + 'static>(
    path: &Path,
    write: impl FnOnce(&File) -> std::result::Result<(), E>,
) -> Result<()> {
    let failed = |error: io::Error| failure(path, &error);
    let replacement = Replacement::new(path).map_err(failed)?;
    write(replacement.temporary.as_file()).map_err(|error| failure(path, &error))?;
    replacement.take_permissions().map_err(failed)?;
    replacement.finish().map_err(failed)
}

fn failure(path: &Path, error: &(dyn std::error::Error + 'static)) -> Error {
    let problem = format!("the file {:?} cannot be written", path.to_string_lossy());
    Error::new(ErrorKind::Output, WRITE, problem).caused_by(error)
}

struct Replacement {
    destination: Destination,
    temporary: NamedTempFile,
}

impl Replacement {
    fn new(path: &Path) -> io::Result<Self> {
        let destination = destination(path)?;
        let directory = match destination.path.parent() {
            Some(parent) if parent != Path::new("") => parent,
            _ => Path::new("."),
        };
        let temporary = temporary_file(directory, destination.replaced.is_some())?;
        Ok(Self {
            destination,
            temporary,
        })
    }

    fn take_permissions(&self) -> io::Result<()> {
        let Some(replaced) = &self.destination.replaced else {
            return Ok(());
        };
        let file = self.temporary.as_file();
        let new = file.metadata()?;
        let current = kept_permissions(&new, &new);
        let wanted = kept_permissions(replaced, &new);
        change_permissions(&current, wanted, |wanted| file.set_permissions(wanted))
    }

    fn finish(self) -> io::Result<()> {
        self.temporary.as_file().sync_all()?;
        self.temporary.persist(&self.destination.path)?;
        Ok(())
    }
}

struct Destination {
    path: PathBuf,
    replaced: Option<Metadata>,
}

fn destination(path: &Path) -> io::Result<Destination> {
    let metadata = match path.symlink_metadata() {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if !ends_in_file_name(path) {
                let problem = "the path does not end in a file name";
                return Err(io::Error::new(io::ErrorKind::InvalidInput, problem));
            }
            return Ok(Destination {
                path: path.to_owned(),
                replaced: None,
            });
        }
        Err(error) => return Err(error),
    };
    let (path, metadata) = if metadata.is_symlink() {
        let real = path.canonicalize().map_err(|error| {
            let problem = "the path is a symbolic link to a file that does not exist";
            explain_missing(error, problem)
        })?;
        let metadata = real.metadata()?;
        (real, metadata)
    } else {
        (path.to_owned(), metadata)
    };
    if metadata.is_dir() {
        let problem = "the path is a directory";
        return Err(io::Error::new(io::ErrorKind::IsADirectory, problem));
    }
    let is_kept = cfg!(unix) && metadata.is_file();
    Ok(Destination {
        path,
        replaced: is_kept.then_some(metadata),
    })
}

fn ends_in_file_name(path: &Path) -> bool {
    path.file_name().is_some_and(|name| {
        let bytes = path.as_os_str().as_encoded_bytes();
        bytes.ends_with(name.as_encoded_bytes())
    })
}

fn explain_missing(error: io::Error, problem: impl Into<String>) -> io::Error {
    if error.kind() == io::ErrorKind::NotFound {
        io::Error::new(io::ErrorKind::NotFound, problem.into())
    } else {
        error
    }
}

fn kept_permissions(replaced: &Metadata, new: &Metadata) -> Permissions {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
        Permissions::from_mode(kept_mode(replaced.mode(), replaced.gid(), new.gid()))
    }
    #[cfg(not(unix))]
    {
        let _ = new;
        replaced.permissions()
    }
}

#[cfg(unix)]
fn kept_mode(mode: u32, old_group: u32, new_group: u32) -> u32 {
    let group_bits = if old_group == new_group { 0o070 } else { 0 };
    mode & (0o707 | group_bits)
}

fn change_permissions(
    current: &Permissions,
    wanted: Permissions,
    change: impl FnOnce(Permissions) -> io::Result<()>,
) -> io::Result<()> {
    if *current == wanted {
        return Ok(());
    }
    change(wanted)
}

fn temporary_file(directory: &Path, is_private: bool) -> io::Result<NamedTempFile> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(if is_private { 0o600 } else { 0o666 });
    }
    #[cfg(not(unix))]
    let _ = is_private;
    tempfile::Builder::new()
        .prefix(".soma-render-")
        .make_in(directory, |path| options.open(path))
        .map_err(|error| {
            let name = directory.to_string_lossy();
            explain_missing(error, format!("the directory {name:?} does not exist"))
        })
}

#[cfg(test)]
mod tests {
    use std::error::Error as _;
    use std::io;
    use std::num::NonZeroU32;
    use std::path::Path;

    use exr::prelude::{FlatSamples, read_first_flat_layer_from_file};

    use super::{Layer, RenderedImage, check_output_path, write_exr, write_whole};
    #[cfg(unix)]
    use super::{change_permissions, kept_mode};
    use crate::ErrorKind;
    use crate::render::Channel;

    fn image() -> RenderedImage {
        let vector = |x: f32, y: f32, z: f32| [x.to_bits(), y.to_bits(), z.to_bits(), 7];
        RenderedImage {
            resolution: [2, 1].map(|side| NonZeroU32::new(side).unwrap()),
            layers: vec![
                Layer {
                    channel: Channel::NormalGeometric,
                    pixels: vec![vector(0.0, -1.0, 0.25), vector(1.0e-40, 0.5, -0.0)],
                },
                Layer {
                    channel: Channel::Depth,
                    pixels: vec![vector(1.5, 0.0, 0.0), vector(f32::INFINITY, 0.0, 0.0)],
                },
            ],
        }
    }

    #[test]
    fn write_exr_keeps_every_bit_under_the_names_of_the_channels() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.exr");
        write_exr(&path, &image()).unwrap();

        let read = read_first_flat_layer_from_file(&path).unwrap();
        let layer = &read.layer_data;
        assert_eq!((layer.size.0, layer.size.1), (2, 1));
        assert_eq!(
            layer.attributes.software_name.as_ref().unwrap().to_string(),
            format!("Soma Render {}", crate::VERSION)
        );
        let channels: Vec<(String, Vec<u32>)> = layer
            .channel_data
            .list
            .iter()
            .map(|channel| {
                let FlatSamples::F32(values) = &channel.sample_data else {
                    panic!("{} does not hold 32-bit numbers", channel.name);
                };
                let bits = values.iter().map(|value| value.to_bits()).collect();
                (channel.name.to_string(), bits)
            })
            .collect();
        let expected = [
            ("depth.Z", [1.5, f32::INFINITY]),
            ("normal-geometric.X", [0.0, 1.0e-40]),
            ("normal-geometric.Y", [-1.0, 0.5]),
            ("normal-geometric.Z", [0.25, -0.0]),
        ]
        .map(|(name, values)| (name.to_owned(), values.map(f32::to_bits).to_vec()));
        assert_eq!(channels, expected);
    }

    #[test]
    fn write_exr_replaces_a_file_and_leaves_nothing_else() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.exr");
        std::fs::write(&path, "old").unwrap();
        write_exr(&path, &image()).unwrap();
        assert!(std::fs::read(&path).unwrap().len() > 3);
        assert_eq!(directory.path().read_dir().unwrap().count(), 1);
    }

    #[test]
    fn write_whole_keeps_the_old_file_when_the_write_fails() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.exr");
        std::fs::write(&path, "old").unwrap();
        let error = write_whole(&path, |_| Err(io::Error::other("the disk is full"))).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Output);
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        assert_eq!(directory.path().read_dir().unwrap().count(), 1);
    }

    fn assert_rejects(path: &Path, cause: &str) {
        for result in [check_output_path(path), write_exr(path, &image())] {
            let error = result.unwrap_err();
            assert_eq!(error.kind(), ErrorKind::Output, "{}", path.display());
            assert_eq!(error.source().unwrap().to_string(), cause);
        }
    }

    #[test]
    fn a_path_that_takes_no_file_gives_its_cause() {
        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("no");
        let cause = format!("the directory {missing:?} does not exist");
        assert_rejects(&missing.join("image.exr"), &cause);
        assert_rejects(directory.path(), "the path is a directory");
        for name in ["new/", "new/."] {
            let path = directory.path().join(name);
            assert_rejects(&path, "the path does not end in a file name");
        }
        assert_rejects(Path::new(""), "the path does not end in a file name");
        assert_eq!(directory.path().read_dir().unwrap().count(), 0);
    }

    #[test]
    fn check_output_path_changes_nothing() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.exr");
        check_output_path(&path).unwrap();
        assert_eq!(directory.path().read_dir().unwrap().count(), 0);

        std::fs::write(&path, "old").unwrap();
        check_output_path(&path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        assert_eq!(directory.path().read_dir().unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn write_exr_gives_the_file_the_usual_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir().unwrap();
        let mode = |name: &str| {
            let metadata = directory.path().join(name).metadata().unwrap();
            metadata.permissions().mode()
        };
        write_exr(directory.path().join("image.exr"), &image()).unwrap();
        std::fs::write(directory.path().join("other"), "").unwrap();
        assert_eq!(mode("image.exr"), mode("other"));
    }

    #[cfg(unix)]
    #[test]
    fn write_exr_keeps_the_permissions_of_the_file_that_it_replaces() {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.exr");
        for mode in [0o600, 0o640, 0o400] {
            std::fs::write(&path, "old").unwrap();
            let permissions = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(&path, permissions).unwrap();
            write_exr(&path, &image()).unwrap();

            let metadata = path.metadata().unwrap();
            assert!(metadata.len() > 3);
            assert_eq!(metadata.permissions().mode() & 0o777, mode);
            std::fs::remove_file(&path).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn write_whole_hides_the_image_until_it_has_the_old_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.exr");
        std::fs::write(&path, "old").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        let mut mode = 0;
        write_whole(&path, |file| {
            mode = file.metadata()?.permissions().mode() & 0o777;
            Ok::<_, io::Error>(())
        })
        .unwrap();
        assert_eq!(mode, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn write_exr_replaces_the_file_behind_a_link_and_keeps_the_link() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let directory = tempfile::tempdir().unwrap();
        let private = directory.path().join("private");
        std::fs::create_dir(&private).unwrap();
        let real = private.join("real.exr");
        std::fs::write(&real, "old").unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = directory.path().join("image.exr");
        symlink("private/real.exr", &link).unwrap();

        write_exr(&link, &image()).unwrap();

        assert_eq!(link.read_link().unwrap().to_str(), Some("private/real.exr"));
        let metadata = real.symlink_metadata().unwrap();
        assert!(metadata.is_file() && metadata.len() > 3);
        assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
        assert_eq!(directory.path().read_dir().unwrap().count(), 2);
        assert_eq!(private.read_dir().unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn write_exr_rejects_a_link_without_a_target() {
        let directory = tempfile::tempdir().unwrap();
        let link = directory.path().join("image.exr");
        std::os::unix::fs::symlink("missing.exr", &link).unwrap();
        let cause = "the path is a symbolic link to a file that does not exist";
        assert_rejects(&link, cause);
        assert!(link.is_symlink());
        assert_eq!(directory.path().read_dir().unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn kept_mode_gives_no_access_to_another_group() {
        for (mode, equal, different) in [
            (0o100_640, 0o640, 0o600),
            (0o100_664, 0o664, 0o604),
            (0o106_770, 0o770, 0o700),
            (0o100_600, 0o600, 0o600),
        ] {
            assert_eq!(kept_mode(mode, 5, 5), equal, "{mode:o}");
            assert_eq!(kept_mode(mode, 5, 6), different, "{mode:o}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn change_permissions_fails_only_when_a_change_is_needed() {
        use std::fs::Permissions;
        use std::os::unix::fs::PermissionsExt;

        let refuse = |_| Err(io::Error::from(io::ErrorKind::PermissionDenied));
        let [narrow, wide] = [0o600, 0o644].map(Permissions::from_mode);
        change_permissions(&wide, wide.clone(), refuse).unwrap();
        let error = change_permissions(&wide, narrow, refuse).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    }
}
