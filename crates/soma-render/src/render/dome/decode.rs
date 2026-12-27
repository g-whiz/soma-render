use std::collections::HashSet;
use std::error::Error as StdError;
use std::io::Cursor;

use exr::meta::MetaData;
use exr::meta::attribute::{Chromaticities, EnvironmentMap};
use exr::meta::header::Header;
use exr::prelude::{ReadChannels as _, ReadLayers as _, Vec2};
use image::codecs::hdr::HdrDecoder;

use super::radiance;
use crate::render::problems::Short;
use crate::render::spectrum::{REC_709_PRIMARIES, REC_709_WHITE};
use crate::scene::Image;
use crate::scene::check::{to_index, to_u64};
use crate::{Error, ErrorKind, Result};

const READ: &str = "read the image of a dome light";

const MAX_WIDTH: u32 = 16_384;
const MAX_HEIGHT: u32 = 8_192;
const MAX_BLOCK_BYTES: u64 = 16 * MAX_WIDTH as u64 * MAX_HEIGHT as u64;
const OFFSET_BYTES: u64 = 8;

const EXR_SIGNATURE: &[u8] = &[0x76, 0x2f, 0x31, 0x01];
const RADIANCE_SIGNATURES: [&[u8]; 2] = [b"#?RADIANCE", b"#?RGBE"];

const LARGEST_DIFFERENCE: f64 = 1.0e-3;

pub(super) struct Decoder<'a> {
    pub(super) ignored_exposure: Option<f32>,
    subject: String,
    size: [u32; 2],
    format: Format<'a>,
}

enum Format<'a> {
    Exr { bytes: &'a [u8], part: usize },
    Radiance { scanlines: &'a [u8] },
}

#[derive(Debug)]
pub(super) struct Pixels {
    pub(super) size: [u32; 2],
    pub(super) texels: Vec<[f32; 4]>,
    pub(super) negative_values: u64,
}

pub(super) struct Problem {
    text: String,
    cause: Option<Box<dyn StdError>>,
}

pub(super) type Attempt<T> = std::result::Result<T, Problem>;

impl From<&str> for Problem {
    fn from(text: &str) -> Self {
        Self::from(text.to_owned())
    }
}

impl From<String> for Problem {
    fn from(text: String) -> Self {
        Self { text, cause: None }
    }
}

impl Problem {
    fn damage(cause: impl StdError + 'static) -> Self {
        Self {
            text: "cannot be decoded".to_owned(),
            cause: Some(Box::new(cause)),
        }
    }

    fn into_error(self, subject: &str) -> Error {
        let detail = format!("{subject} {}", self.text);
        let error = Error::new(ErrorKind::InvalidImage, READ, detail);
        match self.cause {
            Some(cause) => error.caused_by(cause.as_ref()),
            None => error,
        }
    }
}

impl<'a> Decoder<'a> {
    pub(super) fn new(light: &str, image: &'a Image) -> Result<Self> {
        let subject = format!(
            "the image {:?} of the light {:?}",
            Short(&image.name),
            Short(light)
        );
        match read_header(&image.bytes) {
            Ok((size, format, exposure)) => Ok(Self {
                ignored_exposure: exposure.filter(|it| it.to_bits() != 1.0_f32.to_bits()),
                subject,
                size,
                format,
            }),
            Err(problem) => Err(problem.into_error(&subject)),
        }
    }

    pub(super) fn texel_count(&self) -> u64 {
        self.size.map(u64::from).iter().product()
    }

    pub(super) fn decode(self) -> Result<Pixels> {
        let Self {
            subject,
            size,
            format,
            ..
        } = self;
        let texels = match format {
            Format::Exr { bytes, part } => read_exr(bytes, part, size),
            Format::Radiance { scanlines } => radiance::read_pixels(scanlines, size),
        };
        texels
            .and_then(|texels| cleaned(size, texels))
            .map_err(|problem| problem.into_error(&subject))
    }
}

fn read_header(bytes: &[u8]) -> Attempt<([u32; 2], Format<'_>, Option<f32>)> {
    let is_radiance = |signature: &&[u8]| bytes.starts_with(signature);
    if bytes.starts_with(EXR_SIGNATURE) {
        let metadata = MetaData::read_from_buffered(bytes, false).map_err(Problem::damage)?;
        MetaData::validate(&metadata.headers, false).map_err(Problem::damage)?;
        let (size, part) = check_exr(&metadata.headers, bytes)?;
        Ok((size, Format::Exr { bytes, part }, None))
    } else if RADIANCE_SIGNATURES.iter().any(is_radiance) {
        let mut scanlines = bytes;
        let header = HdrDecoder::new_nonstrict(&mut scanlines).map_err(Problem::damage)?;
        let metadata = header.metadata();
        for (name, value) in &metadata.custom_attributes {
            if name == "PRIMARIES" {
                let numbers = value.split_whitespace().map(str::parse);
                let values: std::result::Result<Vec<f32>, _> = numbers.collect();
                check_primaries(&values.map_err(Problem::damage)?)?;
            }
        }
        let size = check_size([metadata.width, metadata.height].map(u64::from))?;
        Ok((size, Format::Radiance { scanlines }, metadata.exposure))
    } else {
        Err("is neither an OpenEXR nor a Radiance HDR file".into())
    }
}

fn check_exr(headers: &[Header], bytes: &[u8]) -> Attempt<([u32; 2], usize)> {
    let mut blocks = 0_u64;
    for header in headers {
        check_size(size_of_layer(header))?;
        let Vec2(width, height) = header.max_block_pixel_size();
        let block_bytes = [width, height, header.channels.bytes_per_pixel]
            .map(to_u64)
            .into_iter()
            .fold(1, u64::saturating_mul);
        if block_bytes > MAX_BLOCK_BYTES {
            return Err("has a block that is too large".into());
        }
        blocks = blocks.saturating_add(to_u64(header.chunk_count));
    }
    if blocks.saturating_mul(OFFSET_BYTES) > to_u64(bytes.len()) {
        return Err("ends before its last block".into());
    }
    let (part, header) = headers
        .iter()
        .enumerate()
        .find(|(_, header)| has_colors(header))
        .ok_or("has no channels R, G, and B")?;
    if header.own_attributes.environment_map == Some(EnvironmentMap::Cube) {
        return Err("shows the faces of a cube, not latitudes and longitudes".into());
    }
    let window = &header.shared_attributes.display_window;
    if window.size != header.layer_size || window.position != header.own_attributes.layer_position {
        return Err("has a data window that differs from its display window".into());
    }
    if let Some(Chromaticities {
        red,
        green,
        blue,
        white,
    }) = header.shared_attributes.chromaticities
    {
        let values = [red, green, blue, white].map(|Vec2(x, y)| [x, y]);
        check_primaries(values.as_flattened())?;
    }
    Ok((check_size(size_of_layer(header))?, part))
}

fn size_of_layer(header: &Header) -> [u64; 2] {
    let Vec2(width, height) = header.layer_size;
    [width, height].map(to_u64)
}

fn has_colors(header: &Header) -> bool {
    let has = |name: &str| {
        let mut channels = header.channels.list.iter();
        channels.any(|channel| channel.name.eq(name))
    };
    !header.deep && has("R") && has("G") && has("B")
}

fn check_size([width, height]: [u64; 2]) -> Attempt<[u32; 2]> {
    let within = |side: u64, limit: u32| u32::try_from(side).ok().filter(|&it| it <= limit);
    match (within(width, MAX_WIDTH), within(height, MAX_HEIGHT)) {
        (Some(0), _) | (_, Some(0)) => Err("has no pixels".into()),
        (Some(width), Some(height)) => Ok([width, height]),
        _ => Err(format!(
            "has {width} by {height} pixels, and the renderer takes at most {MAX_WIDTH} by {MAX_HEIGHT}"
        )
        .into()),
    }
}

fn check_primaries(values: &[f32]) -> Attempt<()> {
    let expected = [REC_709_PRIMARIES.as_flattened(), &REC_709_WHITE].concat();
    let is_near = |(&found, expected): (&f32, &f64)| {
        (f64::from(found) - expected).abs() <= LARGEST_DIFFERENCE
    };
    if values.len() == expected.len() && values.iter().zip(&expected).all(is_near) {
        Ok(())
    } else {
        Err("has other primaries or another white than those of Rec. 709".into())
    }
}

fn check_blocks(bytes: &[u8], part: usize) -> Attempt<()> {
    let file = exr::block::read(Cursor::new(bytes), false).map_err(Problem::damage)?;
    let header = file.headers()[part].clone();
    let blocks = file
        .filter_chunks(false, |_, tile, block| {
            block.layer == part && tile.is_largest_resolution_level()
        })
        .map_err(Problem::damage)?;
    let mut places = HashSet::new();
    for block in blocks {
        let block = block.map_err(Problem::damage)?;
        let is_expected = block.layer_index == part && {
            let place = header
                .get_block_data_indices(&block.compressed_block)
                .map_err(Problem::damage)?;
            let Vec2(column, row) = place.tile_index;
            place.is_largest_resolution_level() && places.insert([column, row])
        };
        if !is_expected {
            return Err("has a block of another part or place".into());
        }
    }
    Ok(())
}

fn read_exr(bytes: &[u8], part: usize, size: [u32; 2]) -> Attempt<Vec<[f32; 4]>> {
    check_blocks(bytes, part)?;
    let [width, height] = size.map(to_index);
    let image = exr::prelude::read()
        .no_deep_data()
        .largest_resolution_level()
        .rgb_channels(
            move |_, _| (vec![[0.0; 4]; width * height], true),
            move |(texels, is_inside), Vec2(column, row), (red, green, blue): (f32, f32, f32)| {
                let line = texels.chunks_exact_mut(width).nth(row);
                match line.and_then(|line| line.get_mut(column)) {
                    Some(texel) => *texel = [red, green, blue, 0.0],
                    None => *is_inside = false,
                }
            },
        )
        .first_valid_layer()
        .all_attributes()
        .from_buffered(Cursor::new(bytes))
        .map_err(Problem::damage)?;
    let (texels, is_inside) = image.layer_data.channel_data.pixels;
    if !is_inside {
        return Err("has pixels outside its data window".into());
    }
    Ok(texels)
}

fn cleaned(size: [u32; 2], mut texels: Vec<[f32; 4]>) -> Attempt<Pixels> {
    let is_invalid = |texel: &[f32; 4]| !texel.iter().all(|value| value.is_finite());
    if let Some(first) = texels.iter().position(is_invalid) {
        let count = texels.iter().filter(|texel| is_invalid(texel)).count();
        let width = to_index(size[0]);
        return Err(format!(
            "has pixels that are infinite or not a number: {count} in total, and the first in column {} of row {}, counted from 0 at the top left",
            first % width,
            first / width
        )
        .into());
    }
    let mut negative_values = 0;
    for value in texels.as_flattened_mut() {
        if *value < 0.0 {
            *value = 0.0;
            negative_values += 1;
        }
    }
    Ok(Pixels {
        size,
        texels,
        negative_values,
    })
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use exr::image::write::layers::WritableLayers;
    use exr::image::{Blocks, Levels};
    use exr::math::RoundingMode;
    use exr::meta::attribute::{Chromaticities, EnvironmentMap};
    use exr::prelude::{
        AnyChannel, AnyChannels, Encoding, FlatSamples, Image as ExrImage, ImageAttributes,
        IntegerBounds, Layer, LayerAttributes, Vec2, WritableImage as _, f16,
    };
    use proptest::prelude::{ProptestConfig, any, prop, proptest};

    use super::{Decoder, Pixels};
    use crate::scene::Image;
    use crate::{Error, ErrorKind, Result};

    type Channels = AnyChannels<FlatSamples>;
    type Picture = ExrImage<Layer<Channels>>;

    const RED: [f32; 6] = [0.0, 1.0, 2.5, 1.0e9, 4.0, 5.0];
    const GREEN: [f32; 6] = [0.5; 6];
    const BLUE: [f32; 6] = [9.0, 8.0, 7.0, 6.0, 5.0, 4.0];

    fn picture(channels: &[(&str, FlatSamples)], encoding: Encoding) -> Picture {
        let channels = channels
            .iter()
            .map(|(name, samples)| AnyChannel::new(*name, samples.clone()))
            .collect();
        ExrImage::from_layer(Layer::new(
            (3, 2),
            LayerAttributes::default(),
            encoding,
            AnyChannels::sort(channels),
        ))
    }

    fn plain() -> Picture {
        let [red, green, blue] = [RED, GREEN, BLUE].map(|it| FlatSamples::F32(it.to_vec()));
        picture(
            &[("R", red), ("G", green), ("B", blue)],
            Encoding::FAST_LOSSLESS,
        )
    }

    fn bytes<'a, L: WritableLayers<'a>>(picture: &'a ExrImage<L>) -> Vec<u8> {
        let mut file = Cursor::new(Vec::new());
        picture
            .write()
            .non_parallel()
            .to_buffered(&mut file)
            .unwrap();
        file.into_inner()
    }

    fn radiance(header: &str, size: &str, pixels: &[[u8; 4]]) -> Vec<u8> {
        let mut bytes = format!("{header}\n\n{size}\n").into_bytes();
        bytes.extend(pixels.as_flattened());
        bytes
    }

    fn read(bytes: &[u8]) -> Result<Pixels> {
        let image = Image {
            name: "sky".into(),
            bytes: bytes.into(),
        };
        Decoder::new("dome", &image)?.decode()
    }

    fn rejected(bytes: &[u8]) -> String {
        let error: Error = read(bytes).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidImage, "{error}");
        let text = error.to_string();
        let start =
            "cannot read the image of a dome light: the image \"sky\" of the light \"dome\" ";
        text.strip_prefix(start).unwrap().to_owned()
    }

    fn replaced(mut bytes: Vec<u8>, attribute: &str, offset: usize, value: &[u8]) -> Vec<u8> {
        let name = attribute.as_bytes();
        let found = bytes.windows(name.len()).position(|part| part == name);
        let start = found.unwrap() + name.len() + 4 + offset;
        bytes[start..start + value.len()].copy_from_slice(value);
        bytes
    }

    fn resized(file: Vec<u8>, [width, height]: [i32; 2]) -> Vec<u8> {
        let end = [width - 1, height - 1].map(i32::to_le_bytes);
        let file = replaced(file, "dataWindow\0box2i\0", 8, end.as_flattened());
        replaced(file, "displayWindow\0box2i\0", 8, end.as_flattened())
    }

    #[test]
    fn decode_returns_the_rows_of_an_exr_file_from_the_top() {
        let halves = |values: [f32; 6]| FlatSamples::F16(values.map(f16::from_f32).to_vec());
        let small = RED.map(|value| value.min(100.0));
        let mixed = [
            ("A", halves([1.0; 6])),
            ("R", halves(small)),
            ("G", FlatSamples::F32(GREEN.to_vec())),
            ("B", halves(BLUE)),
        ];
        for encoding in [Encoding::FAST_LOSSLESS, Encoding::SMALL_LOSSLESS] {
            for (file, red) in [(plain(), RED), (picture(&mixed, encoding), small)] {
                let pixels = read(&bytes(&file)).unwrap();
                assert_eq!((pixels.size, pixels.negative_values), ([3, 2], 0));
                for (index, texel) in pixels.texels.into_iter().enumerate() {
                    assert_eq!(texel, [red[index], GREEN[index], BLUE[index], 0.0]);
                }
            }
        }
    }

    const SMALL: [usize; 2] = [3, 2];
    const LARGE: [usize; 2] = [30, 20];
    const ROW_HEADER_BYTES: usize = 12;
    const PIXEL_BYTES: usize = 12;

    fn part(name: &str, size: [usize; 2], names: [&str; 3], value: f32) -> Layer<Channels> {
        let samples = FlatSamples::F32(vec![value; size[0] * size[1]]);
        let channels = names.map(|name| AnyChannel::new(name, samples.clone()));
        Layer::new(
            (size[0], size[1]),
            LayerAttributes::named(name),
            Encoding::UNCOMPRESSED,
            AnyChannels::sort(channels.into_iter().collect()),
        )
    }

    fn two_parts(names: [&str; 3]) -> Vec<u8> {
        let parts = vec![
            part("small", SMALL, names, 1.0),
            part("large", LARGE, ["R", "G", "B"], 2.0),
        ];
        let mut window =
            ImageAttributes::new(IntegerBounds::from_dimensions(Vec2(SMALL[0], SMALL[1])));
        if names[0] != "R" {
            window.display_window = IntegerBounds::from_dimensions(Vec2(LARGE[0], LARGE[1]));
        }
        bytes(&ExrImage::from_layers(window, parts))
    }

    fn place_of_row(file: &[u8], row: usize) -> usize {
        let row_bytes = |[width, _]: [usize; 2]| ROW_HEADER_BYTES + PIXEL_BYTES * width;
        let end = file.len() - LARGE[1] * row_bytes(LARGE);
        if row < SMALL[1] {
            end - (SMALL[1] - row) * row_bytes(SMALL)
        } else {
            end + (row - SMALL[1]) * row_bytes(LARGE)
        }
    }

    fn with_offset(mut file: Vec<u8>, entry: usize, row: usize) -> Vec<u8> {
        let table = place_of_row(&file, 0) - 8 * (SMALL[1] + LARGE[1]);
        let offset = u64::try_from(place_of_row(&file, row)).unwrap();
        file[table + 8 * entry..][..8].copy_from_slice(&offset.to_le_bytes());
        file
    }

    #[test]
    fn decode_reads_the_first_part_with_colors() {
        for (names, size, value) in [
            (["R", "G", "B"], [3, 2], 1.0),
            (["X", "Y", "Z"], [30, 20], 2.0),
        ] {
            let pixels = read(&two_parts(names)).unwrap();
            assert_eq!(pixels.size, size);
            let count = usize::try_from(size[0] * size[1]).unwrap();
            assert_eq!(pixels.texels, vec![[value, value, value, 0.0]; count]);
        }
    }

    #[test]
    fn decode_rejects_blocks_of_another_part_or_place() {
        let file = two_parts(["R", "G", "B"]);
        assert_eq!(with_offset(file.clone(), 1, 1), file);
        let mut renamed = file.clone();
        renamed[place_of_row(&file, 1)] = 1;
        for damaged in [
            with_offset(file.clone(), 1, 12),
            with_offset(file.clone(), 1, 2),
            with_offset(file.clone(), 1, 0),
            renamed,
        ] {
            assert_eq!(rejected(&damaged), "has a block of another part or place");
        }
    }

    fn with_levels() -> Vec<u8> {
        let level =
            |side: usize| FlatSamples::F32(vec![[0.0, 1.0, 2.0, 3.0, 4.0][side]; side * side]);
        let levels = Levels::Mip {
            rounding_mode: RoundingMode::Down,
            level_data: vec![level(4), level(2), level(1)],
        };
        let channels = ["R", "G", "B"].map(|name| AnyChannel::new(name, levels.clone()));
        let tiled = Encoding {
            blocks: Blocks::Tiles(Vec2(2, 2)),
            ..Encoding::UNCOMPRESSED
        };
        bytes(&ExrImage::from_layer(Layer::new(
            (4, 4),
            LayerAttributes::default(),
            tiled,
            AnyChannels::sort(channels.into_iter().collect()),
        )))
    }

    #[test]
    fn decode_reads_only_the_largest_level() {
        const LEVEL_ENTRIES: [usize; 3] = [4, 1, 1];
        const TILE_HEADER_BYTES: usize = 20;

        let file = with_levels();
        let pixels = read(&file).unwrap();
        assert_eq!(pixels.size, [4, 4]);
        assert_eq!(pixels.texels, [[4.0, 4.0, 4.0, 0.0]; 16]);

        let entries: usize = LEVEL_ENTRIES.iter().sum();
        let tile = TILE_HEADER_BYTES + 4 * PIXEL_BYTES;
        let tiles = file.len() - 5 * tile - TILE_HEADER_BYTES - PIXEL_BYTES;
        let table = tiles - 8 * entries;
        let mut damaged = file.clone();
        damaged.copy_within(table + 8 * 4..table + 8 * 5, table);
        assert_eq!(rejected(&damaged), "has a block of another part or place");
    }

    #[test]
    fn decode_repeats_the_last_pixel_for_each_marker_of_a_radiance_file() {
        let [first, second] = [[128, 64, 0, 129], [0, 128, 0, 129]];
        let marker = |length: u8| [1, 1, 1, length];
        let lines = [first, marker(3), second, marker(44), marker(1), second].concat();
        let file = [b"#?RADIANCE\n\n-Y 1 +X 306\n".to_vec(), lines].concat();
        let texels = read(&file).unwrap().texels;
        let [first, second] = [[1.0, 0.5, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]];
        assert_eq!(texels, [vec![first; 4], vec![second; 302]].concat());
    }

    #[test]
    fn decode_rejects_damaged_runs_of_a_radiance_file() {
        let pixel = [128, 64, 0, 129];
        let marker = |length: u8| [1, 1, 1, length];
        let empty = [vec![pixel], vec![marker(0); 9], vec![pixel]].concat();
        let start = [2, 2, 0, 9];
        for pixels in [
            empty,
            vec![marker(1), pixel],
            vec![pixel, marker(9)],
            vec![pixel, marker(1), marker(1)],
            vec![[2, 2, 0, 8], [137, 3, 137, 4], [137, 5, 137, 129]],
            vec![start, [138, 3, 137, 4], [137, 5, 137, 129]],
            vec![start, [10, 3, 137, 4], [137, 5, 137, 129]],
            vec![start, [0, 137, 3, 137], [4, 137, 5, 137], [129; 4]],
        ] {
            let file = radiance("#?RADIANCE", "-Y 1 +X 9", &pixels);
            assert_eq!(rejected(&file), "has a damaged run of pixels", "{pixels:?}");
        }
    }

    #[test]
    fn decode_returns_the_rows_of_a_radiance_file_from_the_top() {
        let pixels = [
            [128, 64, 0, 129],
            [0, 0, 0, 0],
            [128, 128, 128, 137],
            [255, 1, 2, 128],
        ];
        let expected = [
            [1.0, 0.5, 0.0, 0.0],
            [0.0; 4],
            [256.0, 256.0, 256.0, 0.0],
            [255.0 / 256.0, 1.0 / 256.0, 2.0 / 256.0, 0.0],
        ];
        for header in [
            "#?RADIANCE\nFORMAT=32-bit_rle_rgbe",
            "#?RGBE\nFORMAT=32-bit_rle_rgbe\nEXPOSURE=2.0",
            "#?RADIANCE\nPRIMARIES= 0.640 0.330 0.300 0.600 0.150 0.060 0.3127 0.329",
        ] {
            let read = read(&radiance(header, "-Y 2 +X 2", &pixels)).unwrap();
            assert_eq!(read.size, [2, 2]);
            assert_eq!(read.texels, expected);
        }
    }

    #[test]
    fn new_finds_an_exposure_other_than_one() {
        for (header, expected) in [
            ("#?RADIANCE", None),
            ("#?RADIANCE\nEXPOSURE=1.0", None),
            ("#?RADIANCE\nEXPOSURE=2.0\nEXPOSURE=0.5", None),
            ("#?RADIANCE\nEXPOSURE= 2.0\nEXPOSURE=1.5", Some(3.0)),
        ] {
            let image = Image {
                name: "sky".into(),
                bytes: radiance(header, "-Y 1 +X 1", &[[1; 4]]).into(),
            };
            let decoder = Decoder::new("dome", &image).unwrap();
            assert_eq!(decoder.ignored_exposure, expected, "{header}");
        }
    }

    #[test]
    fn decode_counts_negative_values_and_makes_them_black() {
        let red = FlatSamples::F32(vec![-1.0, 1.0, -0.0, -1.0e-9, 2.0, 0.0]);
        let green = FlatSamples::F32(vec![-2.0, 1.0, 0.0, 3.0, 2.0, 0.0]);
        let channels = [("R", red.clone()), ("G", green), ("B", red)];
        let pixels = read(&bytes(&picture(&channels, Encoding::UNCOMPRESSED))).unwrap();
        assert_eq!(pixels.negative_values, 5);
        assert_eq!(pixels.texels[0], [0.0; 4]);
        assert_eq!(pixels.texels[3], [0.0, 3.0, 0.0, 0.0]);
    }

    #[test]
    fn decode_rejects_values_that_are_not_finite() {
        let mut red = RED;
        red[4] = f32::NAN;
        red[5] = f32::INFINITY;
        let [red, other] = [red, GREEN].map(|it| FlatSamples::F32(it.to_vec()));
        let channels = [("R", red.clone()), ("G", other), ("B", red)];
        assert_eq!(
            rejected(&bytes(&picture(&channels, Encoding::UNCOMPRESSED))),
            "has pixels that are infinite or not a number: 2 in total, and the first in column 1 of row 1, counted from 0 at the top left"
        );
    }

    #[test]
    fn new_rejects_an_exr_file_that_is_not_a_picture_of_the_whole_sky() {
        let mut cube = plain();
        cube.layer_data.attributes.environment_map = Some(EnvironmentMap::Cube);
        assert!(rejected(&bytes(&cube)).contains("faces of a cube"));

        let mut moved = plain();
        moved.layer_data.attributes.layer_position = Vec2(1, 0);
        assert!(rejected(&bytes(&moved)).contains("data window"));

        let samples = FlatSamples::F32(GREEN.to_vec());
        let grey = picture(&[("Y", samples)], Encoding::UNCOMPRESSED);
        assert_eq!(rejected(&bytes(&grey)), "has no channels R, G, and B");
    }

    #[test]
    fn new_accepts_only_the_primaries_of_rec_709() {
        let with = |[x1, y1, x2, y2, x3, y3, x4, y4]: [f32; 8]| {
            let mut wide = plain();
            wide.attributes.chromaticities = Some(Chromaticities {
                red: Vec2(x1, y1),
                green: Vec2(x2, y2),
                blue: Vec2(x3, y3),
                white: Vec2(x4, y4),
            });
            bytes(&wide)
        };
        let rec_709 = [0.64, 0.33, 0.3, 0.6, 0.15, 0.06, 0.3127, 0.329];
        assert!(read(&with(rec_709)).is_ok());
        let rec_2020 = [0.708, 0.292, 0.17, 0.797, 0.131, 0.046, 0.3127, 0.329];
        assert!(rejected(&with(rec_2020)).contains("primaries"));
        let equal_energy = "#?RADIANCE\nPRIMARIES=0.640 0.330 0.290 0.600 0.150 0.060 0.333 0.333";
        for header in [equal_energy, "#?RADIANCE\nPRIMARIES=0.640 0.330"] {
            let file = radiance(header, "-Y 1 +X 1", &[[1; 4]]);
            assert!(rejected(&file).contains("primaries"));
        }
    }

    #[test]
    fn new_rejects_a_size_beyond_the_limit_before_it_reads_a_pixel() {
        for (size, expected) in [
            ([16_385, 1], "has 16385 by 1 pixels"),
            ([1, 8_193], "has 1 by 8193 pixels"),
            ([1 << 29, 1 << 29], "has 536870912 by 536870912 pixels"),
        ] {
            let text = rejected(&resized(bytes(&plain()), size));
            assert!(text.starts_with(expected), "{text}");
            let [width, height] = size;
            let line = format!("-Y {height} +X {width}");
            let text = rejected(&radiance("#?RADIANCE", &line, &[]));
            assert!(text.starts_with(expected), "{text}");
        }
        for line in ["-Y 0 +X 4", "-Y 4 +X 0"] {
            let file = radiance("#?RADIANCE", line, &[]);
            assert_eq!(rejected(&file), "has no pixels");
        }
    }

    #[test]
    fn new_rejects_blocks_that_the_file_cannot_hold() {
        let short = resized(bytes(&plain()), [16_384, 8_192]);
        assert_eq!(rejected(&short), "ends before its last block");

        let samples = FlatSamples::F32(GREEN.to_vec());
        let channels = ["A", "B", "G", "R", "Z"].map(|name| (name, samples.clone()));
        let tiled = Encoding {
            blocks: Blocks::Tiles(Vec2(3, 2)),
            ..Encoding::UNCOMPRESSED
        };
        let large = resized(bytes(&picture(&channels, tiled)), [16_384, 8_192]);
        let sides = [16_384_u32, 8_192].map(u32::to_le_bytes);
        let large = replaced(large, "tiles\0tiledesc\0", 0, sides.as_flattened());
        assert_eq!(rejected(&large), "has a block that is too large");
    }

    #[test]
    fn new_rejects_other_formats_and_damaged_files() {
        for file in [&b""[..], b"\x89PNG\r\n\x1a\n", b"#?RAD"] {
            let expected = "is neither an OpenEXR nor a Radiance HDR file";
            assert_eq!(rejected(file), expected);
        }
        let whole = bytes(&plain());
        let xyz = radiance("#?RADIANCE\nFORMAT=32-bit_rle_xyze", "-Y 1 +X 1", &[[1; 4]]);
        let turned = radiance("#?RADIANCE", "+Y 1 +X 1", &[[1; 4]]);
        let truncated = radiance("#?RADIANCE", "-Y 2 +X 2", &[[2, 3, 4, 129]]);
        for file in [
            &whole[..8],
            &whole[..whole.len() - 4],
            &xyz[..],
            &turned[..],
        ] {
            assert_eq!(rejected(file), "cannot be decoded");
        }
        assert_eq!(rejected(&truncated), "ends before its last pixel");
    }

    fn table_of(kind: u8, file: &[u8]) -> Option<(usize, usize)> {
        match kind {
            0 => Some((place_of_row(file, 0), SMALL[1] + LARGE[1])),
            1 => Some((file.len() - 5 * 68 - 32, 6)),
            _ => None,
        }
        .map(|(end, count)| (end - 8 * count, count))
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(1024))]

        #[test]
        fn decode_survives_changed_bytes(
            changes in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 0..4),
            moves in prop::collection::vec(any::<[prop::sample::Index; 2]>(), 0..3),
            kind in 0_u8..5,
        ) {
            let mut file = match kind {
                0 => two_parts(["R", "G", "B"]),
                1 => with_levels(),
                2 => bytes(&plain()),
                3 => radiance("#?RADIANCE", "-Y 2 +X 9", &[[2, 2, 0, 9], [137, 3, 137, 4], [137, 5, 137, 129]].repeat(2)),
                _ => radiance("#?RADIANCE", "-Y 2 +X 9", &[[9, 8, 7, 130], [1, 1, 1, 4], [6, 5, 4, 131], [1, 1, 1, 3], [1, 1, 1, 0]].repeat(2)),
            };
            if let Some((table, count)) = table_of(kind, &file) {
                for entries in moves {
                    let [from, to] = entries.map(|entry| table + 8 * entry.index(count));
                    file.copy_within(from..from + 8, to);
                }
            }
            for (index, byte) in changes {
                let position = index.index(file.len());
                file[position] = byte;
            }
            if let Err(error) = read(&file) {
                assert_eq!(error.kind(), ErrorKind::InvalidImage);
            }
        }

        #[test]
        fn decode_survives_any_order_of_pixels_and_markers(
            pixels in prop::collection::vec(
                prop::sample::select(vec![[1, 1, 1, 0], [1, 1, 1, 1], [1, 1, 1, 255], [2, 2, 0, 9], [137, 3, 137, 4], [9; 4]]),
                1..40,
            ),
        ) {
            let file = radiance("#?RADIANCE", "-Y 2 +X 9", &pixels);
            match read(&file) {
                Ok(pixels) => assert_eq!(pixels.texels.len(), 18),
                Err(error) => assert_eq!(error.kind(), ErrorKind::InvalidImage),
            }
        }
    }
}
