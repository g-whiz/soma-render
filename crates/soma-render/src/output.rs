//! Writing a rendered image to a file.
//!
//! [`Render::read_image`](crate::render::Render::read_image) returns a
//! [`RenderedImage`], and [`write_exr`] writes it to an EXR file, which
//! holds floating-point numbers.

use std::fmt;
use std::fs::{File, Permissions};
use std::io::{self, BufWriter, Write as _};
use std::num::NonZeroU32;
use std::path::Path;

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
/// of 32-bit floating-point numbers, such as `depth.Z` or
/// `normal-geometric.X`. An existing file is replaced only after everything was
/// written, so it stays as it was when the call fails. On Unix, the new file
/// takes over the access permissions of the file that it replaces.
///
/// # Examples
///
/// See the example of [`Render`](crate::render::Render).
///
/// # Errors
///
/// Returns [`ErrorKind::Output`] when the directory does not take a new file,
/// when the file cannot be written completely, or when the path names a
/// directory.
pub fn write_exr(path: impl AsRef<Path>, image: &RenderedImage) -> Result<()> {
    write_whole(path.as_ref(), |file| write_layers(file, image))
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
    #[expect(
        clippy::expect_used,
        reason = "the encoder sizes the line for its samples, and the trait returns no error"
    )]
    fn extract_line(&self, line: LineRefMut<'_>) {
        let start = line.location.position.y() * self.width + line.location.position.x();
        let pixels = &self.pixels[start..start + line.location.sample_count];
        line.write_samples(|column| f32::from_bits(pixels[column][self.index]))
            .expect("internal error: a line has room for its samples");
    }
}

fn write_whole<E: std::error::Error + 'static>(
    path: &Path,
    write: impl FnOnce(&File) -> std::result::Result<(), E>,
) -> Result<()> {
    let failed = |error: &(dyn std::error::Error + 'static)| {
        let problem = format!("the file {:?} cannot be written", path.to_string_lossy());
        Error::new(ErrorKind::Output, WRITE, problem).caused_by(error)
    };
    let directory = match path.parent() {
        Some(parent) if parent != Path::new("") => parent,
        _ => Path::new("."),
    };
    let kept = permissions_to_keep(path).map_err(|error| failed(&error))?;
    let temporary = temporary_file(directory, kept.is_some()).map_err(|error| failed(&error))?;
    write(temporary.as_file()).map_err(|error| failed(&error))?;
    if let Some(permissions) = kept {
        let file = temporary.as_file();
        file.set_permissions(permissions)
            .map_err(|error| failed(&error))?;
    }
    temporary
        .as_file()
        .sync_all()
        .map_err(|error| failed(&error))?;
    temporary
        .persist(path)
        .map_err(|error| failed(&error.error))?;
    Ok(())
}

fn permissions_to_keep(path: &Path) -> io::Result<Option<Permissions>> {
    match path.symlink_metadata() {
        Ok(metadata) if cfg!(unix) && metadata.is_file() => Ok(Some(metadata.permissions())),
        Ok(_) => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn temporary_file(directory: &Path, is_private: bool) -> io::Result<NamedTempFile> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(".soma-render-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = if is_private { 0o600 } else { 0o666 };
        builder.permissions(Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    let _ = is_private;
    builder.tempfile_in(directory)
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::num::NonZeroU32;

    use exr::prelude::{FlatSamples, read_first_flat_layer_from_file};

    use super::{Layer, RenderedImage, write_exr, write_whole};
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

    #[test]
    fn write_exr_reports_a_path_that_takes_no_file() {
        let directory = tempfile::tempdir().unwrap();
        for path in [
            directory.path().to_owned(),
            directory.path().join("no/image.exr"),
        ] {
            let error = write_exr(&path, &image()).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::Output, "{}", path.display());
        }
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
}
