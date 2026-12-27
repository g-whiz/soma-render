//! Writing a rendered image to a file.
//!
//! [`Render::read_image`](crate::render::Render::read_image) returns a
//! [`RenderedImage`], and [`write_exr`] writes it to an EXR file, which holds
//! the values that the renderer computed. [`write_png`] writes a preview of the
//! colours or of one channel, which is a picture for a person to look at.
//! [`check_output_path`] finds a path that cannot be written before the time for
//! a render is spent.

use std::fmt;
use std::fs::{File, Metadata, OpenOptions, Permissions};
use std::io::{self, BufWriter, Write as _};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use exr::block::lines::LineRefMut;
use exr::image::write::samples::{SamplesWriter, WritableSamples};
use exr::math::RoundingMode;
use exr::meta::attribute::{AttributeValue, LevelMode, SampleType};
use exr::meta::header::Header;
use exr::prelude::{
    AnyChannel, AnyChannels, Encoding, Image, ImageAttributes, IntegerBounds, LayerAttributes,
    Text, WritableImage as _,
};
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder as _, ImageResult};
use tempfile::NamedTempFile;

use crate::error::require;
use crate::render::{Channel, ColorMode, Kernel, PathTracingSettings, Region, Values};
use crate::scene::check::to_index;
use crate::temporary::Listing;
use crate::{Error, ErrorKind, Result, VERSION};

mod preview;

const WRITE: &str = "write the image";
const SAMPLES_ATTRIBUTE: &str = "soma.samples";
const SEED_ATTRIBUTE: &str = "soma.seed";
const KERNEL_ATTRIBUTE: &str = "soma.kernel";
const MAX_DEPTH_ATTRIBUTE: &str = "soma.max-depth";
const COLOR_ATTRIBUTE: &str = "soma.color";
const WAVELENGTHS_ATTRIBUTE: &str = "soma.wavelengths";

/// An image in the memory of the computer, with the colours of the
/// [`View`](crate::render::View) and the channels that the
/// [`RenderTarget`](crate::render::RenderTarget) named.
///
/// It needs no GPU, and it can move to another thread.
#[derive(Clone, PartialEq, Eq)]
pub struct RenderedImage {
    pub(crate) resolution: [NonZeroU32; 2],
    pub(crate) region: Region,
    pub(crate) colors: Option<Colors>,
    pub(crate) layers: Vec<Layer>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Colors {
    pub(crate) pixels: Vec<[u32; 4]>,
    pub(crate) samples: u32,
    pub(crate) seed: u32,
    pub(crate) path_tracing: Option<PathTracingSettings>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Layer {
    pub(crate) channel: Channel,
    pub(crate) pixels: Vec<[u32; 4]>,
}

impl RenderedImage {
    /// Returns the width and the height of the whole image in pixels, also when
    /// only a [`Region`] of it was rendered.
    #[must_use]
    pub fn resolution(&self) -> [NonZeroU32; 2] {
        self.resolution
    }
}

impl fmt::Debug for RenderedImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            resolution,
            region,
            colors,
            layers,
        } = self;
        let channels: Vec<Channel> = layers.iter().map(|layer| layer.channel).collect();
        f.debug_struct("RenderedImage")
            .field("resolution", resolution)
            .field("region", region)
            .field("has_colors", &colors.is_some())
            .field("channels", &channels)
            .finish_non_exhaustive()
    }
}

/// Writes an image to an EXR file without a loss of precision.
///
/// EXR is the format of `OpenEXR`, and most programs for visual effects read it.
///
/// The file has one part, in which each component of a [`Channel`] is a channel,
/// such as `depth.Z` or `normal-geometric.X`. The colours of a
/// [`View`](crate::render::View) are the channels `R`, `G`, and `B`, as linear
/// Rec. 709 values. Linear means that the numbers are proportional to light, and
/// Rec. 709 is the standard that defines the red, green, and blue of sRGB.
///
/// An identifier, such as `object.id`, and a number of samples, such as
/// `samples.count`, are 32-bit unsigned integers, and every other value is a
/// 32-bit floating-point number. When only a [`Region`] was rendered, the data
/// window of the file is that region, and the display window is the whole
/// image.
///
/// A file with colours also has these attributes, from which
/// another render can repeat the image:
///
/// - `soma.samples` is the number of samples of each pixel as a whole number.
///   When the render was stopped early, only the complete passes count.
/// - `soma.seed` is the seed as text, because the whole numbers of the format
///   cannot hold every seed.
/// - `soma.kernel` is the [`Kernel`] that made the
///   colours, which is `path` for the path tracer or `debug` for a view.
/// - `soma.max-depth` is
///   [`PathTracingSettings::max_depth`](crate::render::PathTracingSettings::max_depth)
///   as a whole number. Only a file from the path tracer has it.
/// - `soma.color` is the type that carried light in the shaders, which is `rgb`
///   or `spectral`. The colours of every [`View`](crate::render::View) are
///   `rgb`.
/// - `soma.wavelengths` is the number of wavelengths that a sample carried
///   together. Only a `spectral` file has it.
///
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

/// What [`write_png`] shows of an image.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum PreviewSource {
    /// The colours of a [`View`](crate::render::View).
    Image(ImagerSettings),
    /// One channel.
    Channel(Channel),
}

/// How the colours of a [`View`](crate::render::View) become colours for a
/// screen.
///
/// The default leaves the brightness as it is.
///
/// # Examples
///
/// ```
/// use soma_render::output::ImagerSettings;
///
/// let mut brighter = ImagerSettings::default();
/// brighter.exposure = 1.0;
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct ImagerSettings {
    /// The change of the brightness in stops, which is finite. Each stop doubles
    /// the brightness, and 0 leaves it as it is.
    pub exposure: f32,
}

/// Writes a preview of an image to a PNG file with 8 bits for each colour.
///
/// The picture shows only the [`Region`] that was rendered. Its colours are for
/// a person to look at, so read values from the file of [`write_exr`] instead.
///
/// The colours of a [`View`](crate::render::View) get the brightness of the
/// exposure and the curve of sRGB, which most screens expect. A value above 1
/// is as bright as 1.
///
/// The kind of a channel decides how a value becomes a colour:
///
/// - The three components of a normal or a tangent become red, green, and blue,
///   from dark for -1 to bright for 1.
/// - A base colour or an emission is shown as a colour, in the same way as the
///   colours of a view without an exposure.
/// - Each identifier gets a colour, which is the same in every picture and
///   clearly different from that of the next identifier. The identifier 0,
///   which means none, is black. Two identifiers that are far apart can get
///   nearly the same colour.
/// - Every other value goes from dark for the smallest finite value of the
///   channel to bright for the largest. Positive infinity is as bright as the
///   largest value. A channel with one component is grey, and a channel with
///   two has no blue.
///
/// An existing file is replaced in the same way as by [`write_exr`].
///
/// # Examples
///
/// This example needs a GPU driver, so it is compiled but not run:
///
/// ```no_run
/// use soma_render::node::NodeLibrary;
/// use soma_render::output::{ImagerSettings, PreviewSource, write_png};
/// use soma_render::render::{CancelToken, Channel, PassStatus, Render, RenderTarget};
/// # fn example(
/// #     context: &soma_render::gpu::GpuContext,
/// #     scene: &soma_render::scene::Scene,
/// #     camera: soma_render::scene::CameraId,
/// # ) -> soma_render::Result<()> {
///
/// let mut target = RenderTarget::new(camera);
/// target.aovs = vec![Channel::Instance];
/// let mut render = Render::new(context, scene, &target, &NodeLibrary::new())?;
/// let cancel = CancelToken::new();
/// while let PassStatus::Added { .. } = render.render_pass(&cancel)? {}
/// let image = render.read_image()?;
/// let colors = PreviewSource::Image(ImagerSettings::default());
/// write_png("/tmp/solid.png", &image, colors)?;
/// let instances = PreviewSource::Channel(Channel::Instance);
/// write_png("/tmp/instances.png", &image, instances)?;
/// # Ok(())
/// # }
/// ```
///
/// # Errors
///
/// Returns [`ErrorKind::Output`] when the image does not hold the colours or the
/// channel, and in every case in which [`write_exr`] returns it. Returns
/// [`ErrorKind::InvalidValue`] when the exposure is not finite.
///
/// # Platform support
///
/// The access permissions of the file are those that [`write_exr`] gives.
pub fn write_png(
    path: impl AsRef<Path>,
    image: &RenderedImage,
    source: PreviewSource,
) -> Result<()> {
    let bytes = preview_bytes(image, source)?;
    write_whole(path.as_ref(), |file| {
        write_preview(file, image.region, &bytes)
    })
}

fn preview_bytes(image: &RenderedImage, source: PreviewSource) -> Result<Vec<u8>> {
    let missing = |problem: String| Error::new(ErrorKind::Output, WRITE, problem);
    match source {
        PreviewSource::Image(ImagerSettings { exposure }) => {
            require(exposure.is_finite(), WRITE, "the exposure is not finite")?;
            let colors = image.colors.as_ref().ok_or_else(|| {
                missing("the image has no colours, because it holds only channels".to_owned())
            })?;
            Ok(preview::rgb_bytes_of_colors(&colors.pixels, exposure))
        }
        PreviewSource::Channel(channel) => {
            let mut layers = image.layers.iter();
            let layer = layers
                .find(|layer| layer.channel == channel)
                .ok_or_else(|| {
                    missing(format!("the image does not hold the channel `{channel}`"))
                })?;
            Ok(preview::rgb_bytes(channel, &layer.pixels))
        }
    }
}

fn write_preview(file: &File, region: Region, bytes: &[u8]) -> ImageResult<()> {
    let [width, height] = region.size.map(NonZeroU32::get);
    let mut writer = BufWriter::new(file);
    PngEncoder::new(&mut writer).write_image(bytes, width, height, ExtendedColorType::Rgb8)?;
    writer.flush()?;
    Ok(())
}

/// Checks that [`write_exr`] or [`write_png`] can create a file at a path.
///
/// Call this before a long render. It creates a temporary file in the directory
/// of the path and removes it again, and it leaves an existing file as it is.
/// The write can still fail later, for example when the disk is full or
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
    let lengths = |size: [NonZeroU32; 2]| {
        let [width, height] = size.map(|side| to_index(side.get()));
        (width, height)
    };
    let (width, height) = lengths(image.region.size);
    let [left, top] = image.region.offset.map(checked_i32);
    let layers = image.layers.iter().flat_map(|layer| {
        let components = layer.channel.components().iter().enumerate();
        components.map(move |(index, component)| {
            let samples = Component {
                pixels: &layer.pixels,
                width,
                index,
                values: layer.channel.values(),
            };
            let name = format!("{}.{component}", layer.channel);
            AnyChannel::new(name.as_str(), samples)
        })
    });
    let colors = image.colors.iter().flat_map(|colors| {
        let components = ["R", "G", "B"].into_iter().enumerate();
        components.map(move |(index, name)| {
            let samples = Component {
                pixels: &colors.pixels,
                width,
                index,
                values: Values::Measurement,
            };
            AnyChannel::new(name, samples)
        })
    });
    let channels = colors.chain(layers).collect();
    let attributes = LayerAttributes {
        software_name: Some(format!("Soma Render {VERSION}").as_str().into()),
        layer_position: (left, top).into(),
        other: image.colors.iter().flat_map(sampling_attributes).collect(),
        ..LayerAttributes::default()
    };
    let display = IntegerBounds::from_dimensions(lengths(image.resolution));
    let layer = exr::image::Layer::new(
        (width, height),
        attributes,
        Encoding::SMALL_LOSSLESS,
        AnyChannels::sort(channels),
    );
    let mut writer = BufWriter::new(file);
    Image::new(ImageAttributes::new(display), layer)
        .write()
        .to_buffered(&mut writer)?;
    writer.flush()?;
    Ok(())
}

fn sampling_attributes(colors: &Colors) -> Vec<(Text, AttributeValue)> {
    let text = |value: &str| AttributeValue::Text(value.into());
    let number = |value| AttributeValue::I32(checked_i32(value));
    let kernel = colors
        .path_tracing
        .map_or_else(Kernel::default, Kernel::from);
    let mode = colors
        .path_tracing
        .map_or(ColorMode::Rgb, |settings| settings.color);
    let wavelengths = match mode {
        ColorMode::Rgb => None,
        ColorMode::Spectral { wavelengths } => Some(wavelengths.get()),
    };
    let max_depth = colors.path_tracing.map(|settings| settings.max_depth);
    let mut attributes = vec![
        (SAMPLES_ATTRIBUTE.into(), number(colors.samples)),
        (SEED_ATTRIBUTE.into(), text(&colors.seed.to_string())),
        (KERNEL_ATTRIBUTE.into(), text(kernel.name())),
        (COLOR_ATTRIBUTE.into(), text(mode.name())),
    ];
    attributes.extend(max_depth.map(|depth| (MAX_DEPTH_ATTRIBUTE.into(), number(depth))));
    attributes.extend(wavelengths.map(|count| (WAVELENGTHS_ATTRIBUTE.into(), number(count))));
    attributes
}

#[expect(
    clippy::expect_used,
    reason = "the limits of the film, the samples, the depth, and the wavelengths are far below the largest i32"
)]
fn checked_i32(value: u32) -> i32 {
    i32::try_from(value).expect("internal error: the target was checked before the render")
}

#[derive(Clone, Copy)]
struct Component<'image> {
    pixels: &'image [[u32; 4]],
    width: usize,
    index: usize,
    values: Values,
}

impl<'image> WritableSamples<'_> for Component<'image> {
    type Writer = Component<'image>;

    fn sample_type(&self) -> SampleType {
        match self.values {
            Values::Identifier | Values::Count => SampleType::U32,
            Values::Color | Values::Direction | Values::Measurement => SampleType::F32,
        }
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
        let bits = |column: usize| pixels[column][self.index];
        let written = match self.values {
            Values::Identifier | Values::Count => line.write_samples(bits),
            Values::Color | Values::Direction | Values::Measurement => {
                line.write_samples(|column| f32::from_bits(bits(column)))
            }
        };
        #[expect(
            clippy::expect_used,
            reason = "the encoder sizes the line for its samples, and the trait returns no error"
        )]
        written.expect("internal error: a line has room for its samples");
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
    _listing: Listing,
}

impl Replacement {
    fn new(path: &Path) -> io::Result<Self> {
        let destination = destination(path)?;
        let directory = match destination.path.parent() {
            Some(parent) if parent != Path::new("") => parent,
            _ => Path::new("."),
        };
        let create = || temporary_file(directory, destination.replaced.is_some());
        let (temporary, listing) = Listing::create(create, NamedTempFile::path)?;
        Ok(Self {
            destination,
            temporary,
            _listing: listing,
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

    use exr::meta::attribute::AttributeValue;
    use exr::prelude::{FlatSamples, Text, read_first_flat_layer_from_file};

    use super::{
        Colors, ImagerSettings, Layer, PreviewSource, RenderedImage, Replacement,
        check_output_path, write_exr, write_png, write_whole,
    };
    #[cfg(unix)]
    use super::{change_permissions, kept_mode};
    use crate::ErrorKind;
    use crate::render::{Channel, ColorMode, PathTracingSettings, Region, WavelengthCount};
    use crate::temporary::remove_listed_in;

    #[test]
    fn the_temporary_file_of_an_image_is_listed_until_the_image_is_complete() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.exr");
        let files = || directory.path().read_dir().unwrap().count();
        let replacement = Replacement::new(&path).unwrap();
        assert_eq!(files(), 1);
        remove_listed_in(directory.path());
        assert_eq!(files(), 0);
        assert!(replacement.finish().is_err());

        Replacement::new(&path).unwrap().finish().unwrap();
        remove_listed_in(directory.path());
        assert!(path.exists());
    }

    fn sides(width: u32, height: u32) -> [NonZeroU32; 2] {
        [width, height].map(|side| NonZeroU32::new(side).unwrap())
    }

    fn image() -> RenderedImage {
        let vector = |x: f32, y: f32, z: f32| [x.to_bits(), y.to_bits(), z.to_bits(), 7];
        RenderedImage {
            resolution: sides(2, 1),
            region: Region {
                offset: [0, 0],
                size: sides(2, 1),
            },
            colors: None,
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
        assert!(layer.attributes.other.is_empty());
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

    fn region_of_identifiers() -> RenderedImage {
        let identifiers = [[0, 9, 9, 9], [1, 9, 9, 9], [u32::MAX, 9, 9, 9]];
        RenderedImage {
            resolution: sides(40, 30),
            region: Region {
                offset: [37, 29],
                size: sides(3, 1),
            },
            colors: None,
            layers: vec![Layer {
                channel: Channel::Object,
                pixels: identifiers.to_vec(),
            }],
        }
    }

    #[test]
    fn write_exr_names_and_types_the_components_of_every_channel() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.exr");
        let [number, whole] = ["F32", "U32"];
        let mut expected = vec![
            ("base-color.B", number),
            ("base-color.G", number),
            ("base-color.R", number),
            ("emission.B", number),
            ("emission.G", number),
            ("emission.R", number),
            ("ior.V", number),
            ("metallic.V", number),
            ("opacity.V", number),
            ("roughness.V", number),
            ("barycentrics.U", number),
            ("barycentrics.V", number),
            ("depth.Z", number),
            ("facing.id", whole),
            ("instance.id", whole),
            ("material.id", whole),
            ("object.id", whole),
            ("primitive.id", whole),
            ("uv.U", number),
            ("uv.V", number),
            ("invalid.count", whole),
            ("samples.count", whole),
            ("variance.Y", number),
        ];
        let vectors = [
            [
                "normal-geometric.X",
                "normal-geometric.Y",
                "normal-geometric.Z",
            ],
            ["normal-shading.X", "normal-shading.Y", "normal-shading.Z"],
            ["normal-smooth.X", "normal-smooth.Y", "normal-smooth.Z"],
            ["normal-tangent.X", "normal-tangent.Y", "normal-tangent.Z"],
            ["position.X", "position.Y", "position.Z"],
            ["tangent.X", "tangent.Y", "tangent.Z"],
        ];
        expected.extend(vectors.as_flattened().iter().map(|&name| (name, number)));
        expected.sort_unstable();

        let layers = Channel::ALL.iter().map(|&channel| Layer {
            channel,
            pixels: vec![[0, 1, 2, 9]],
        });
        let image = RenderedImage {
            resolution: sides(1, 1),
            region: Region {
                offset: [0, 0],
                size: sides(1, 1),
            },
            colors: None,
            layers: layers.collect(),
        };
        write_exr(&path, &image).unwrap();

        let read = read_first_flat_layer_from_file(&path).unwrap();
        for (channel, (name, kind)) in read.layer_data.channel_data.list.iter().zip(&expected) {
            let (found, bits) = match &channel.sample_data {
                FlatSamples::F32(values) => (number, values[0].to_bits()),
                FlatSamples::U32(values) => (whole, values[0]),
                FlatSamples::F16(_) => panic!("{name} holds 16-bit numbers"),
            };
            assert_eq!((channel.name.to_string().as_str(), found), (*name, *kind));
            let component = match name.rsplit_once('.').unwrap().1 {
                "Y" if *name != "variance.Y" => 1,
                "G" => 1,
                "V" if ["uv.V", "barycentrics.V"].contains(name) => 1,
                "B" => 2,
                "Z" if *name != "depth.Z" => 2,
                _ => 0,
            };
            assert_eq!(bits, component, "{name}");
        }
        assert_eq!(read.layer_data.channel_data.list.len(), expected.len());
    }

    #[test]
    fn write_exr_places_a_region_of_whole_numbers_in_the_image() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.exr");
        write_exr(&path, &region_of_identifiers()).unwrap();

        let read = read_first_flat_layer_from_file(&path).unwrap();
        let display = read.attributes.display_window;
        assert_eq!((display.position.0, display.position.1), (0, 0));
        assert_eq!((display.size.0, display.size.1), (40, 30));
        let layer = read.layer_data;
        let position = layer.attributes.layer_position;
        assert_eq!((position.0, position.1), (37, 29));
        assert_eq!((layer.size.0, layer.size.1), (3, 1));
        let [channel] = layer.channel_data.list.as_slice() else {
            panic!("the file does not have one channel");
        };
        assert_eq!(channel.name.to_string(), "object.id");
        let FlatSamples::U32(values) = &channel.sample_data else {
            panic!("the identifiers are not 32-bit whole numbers");
        };
        assert_eq!(values, &[0, 1, u32::MAX]);
    }

    #[test]
    fn write_png_writes_eight_bits_for_each_color_of_the_region() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.png");
        std::fs::write(&path, "old").unwrap();
        write_png(
            &path,
            &region_of_identifiers(),
            PreviewSource::Channel(Channel::Object),
        )
        .unwrap();
        let image::DynamicImage::ImageRgb8(picture) = image::open(&path).unwrap() else {
            panic!("the picture does not have 8 bits for each colour");
        };
        assert_eq!(picture.dimensions(), (3, 1));
        assert_eq!(picture.get_pixel(0, 0).0, [0; 3]);
        assert_ne!(picture.get_pixel(1, 0), picture.get_pixel(2, 0));

        write_png(
            &path,
            &image(),
            PreviewSource::Channel(Channel::NormalGeometric),
        )
        .unwrap();
        let picture = image::open(&path).unwrap().into_rgb8();
        assert_eq!(picture.get_pixel(0, 0).0, [128, 0, 159]);
        assert_eq!(directory.path().read_dir().unwrap().count(), 1);
    }

    fn image_of_colors() -> RenderedImage {
        let color = |r: f32, g: f32, b: f32| [r.to_bits(), g.to_bits(), b.to_bits(), 7];
        RenderedImage {
            colors: Some(Colors {
                pixels: vec![color(0.5, 0.25, 2.0), color(-1.0, 0.002, 1.0e-40)],
                samples: 1 << 24,
                seed: u32::MAX,
                path_tracing: None,
            }),
            ..image()
        }
    }

    #[test]
    fn write_exr_writes_the_colors_beside_the_channels() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.exr");
        write_exr(&path, &image_of_colors()).unwrap();

        let read = read_first_flat_layer_from_file(&path).unwrap();
        let attributes = &read.layer_data.attributes.other;
        assert_eq!(attributes.len(), 4);
        assert_eq!(
            attributes[&Text::from("soma.kernel")],
            AttributeValue::Text("debug".into())
        );
        assert_eq!(
            attributes[&Text::from("soma.color")],
            AttributeValue::Text("rgb".into())
        );
        assert_eq!(
            attributes[&Text::from("soma.samples")],
            AttributeValue::I32(16_777_216)
        );
        assert_eq!(
            attributes[&Text::from("soma.seed")],
            AttributeValue::Text("4294967295".into())
        );

        let channels = &read.layer_data.channel_data.list;
        let values = |wanted: &str| {
            let mut channels = channels.iter();
            let channel = channels.find(|channel| channel.name.to_string() == wanted);
            let FlatSamples::F32(values) = &channel.unwrap().sample_data else {
                panic!("{wanted} does not hold 32-bit numbers");
            };
            values.iter().map(|it| it.to_bits()).collect::<Vec<_>>()
        };
        assert_eq!(channels.len(), 7);
        assert_eq!(values("R"), [0.5, -1.0].map(f32::to_bits));
        assert_eq!(values("G"), [0.25, 0.002].map(f32::to_bits));
        assert_eq!(values("B"), [2.0, 1.0e-40].map(f32::to_bits));
        assert_eq!(values("depth.Z"), [1.5, f32::INFINITY].map(f32::to_bits));
    }

    #[test]
    fn write_exr_records_the_settings_of_the_path_tracer() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.exr");
        let mut image = image_of_colors();
        let settings = PathTracingSettings {
            color: ColorMode::Spectral {
                wavelengths: WavelengthCount::new(7).unwrap(),
            },
            max_depth: 1024,
        };
        image.colors.as_mut().unwrap().path_tracing = Some(settings);
        write_exr(&path, &image).unwrap();

        let read = read_first_flat_layer_from_file(&path).unwrap();
        let attributes = &read.layer_data.attributes.other;
        assert_eq!(attributes.len(), 6);
        for (name, value) in [
            ("soma.kernel", AttributeValue::Text("path".into())),
            ("soma.max-depth", AttributeValue::I32(1024)),
            ("soma.color", AttributeValue::Text("spectral".into())),
            ("soma.wavelengths", AttributeValue::I32(7)),
        ] {
            assert_eq!(attributes[&Text::from(name)], value);
        }
    }

    #[test]
    fn write_png_shows_the_colors_with_their_exposure() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.png");
        for (exposure, expected) in [
            (0.0, [[188, 137, 255], [0, 7, 0]]),
            (1.0, [[255, 188, 255], [0, 13, 0]]),
            (-1.0, [[137, 99, 255], [0, 3, 0]]),
        ] {
            let source = PreviewSource::Image(ImagerSettings { exposure });
            write_png(&path, &image_of_colors(), source).unwrap();
            let picture = image::open(&path).unwrap().into_rgb8();
            let pixels: Vec<[u8; 3]> = picture.pixels().map(|pixel| pixel.0).collect();
            assert_eq!(pixels, expected, "{exposure}");
        }
    }

    #[test]
    fn write_png_rejects_missing_colors_and_an_exposure_that_is_not_finite() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.png");
        let write = |image: RenderedImage, exposure| {
            let source = PreviewSource::Image(ImagerSettings { exposure });
            write_png(&path, &image, source)
        };
        let error = write(image(), 0.0).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Output);
        assert_eq!(
            error.to_string(),
            "cannot write the image: the image has no colours, because it holds only channels"
        );
        for exposure in [f32::NAN, f32::INFINITY] {
            let error = write(image_of_colors(), exposure).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidValue);
        }
        assert!(!path.exists());
    }

    #[test]
    fn write_png_rejects_a_channel_that_the_image_does_not_hold() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.png");
        let error = write_png(&path, &image(), PreviewSource::Channel(Channel::Uv)).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Output);
        assert_eq!(
            error.to_string(),
            "cannot write the image: the image does not hold the channel `uv`"
        );
        assert!(!path.exists());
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
        for result in [
            check_output_path(path),
            write_exr(path, &image()),
            write_png(path, &image(), PreviewSource::Channel(Channel::Depth)),
        ] {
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
