use crate::render::{Channel, IDENTIFIER_COLORS, Values};

const WHITE: f64 = 255.0;

pub(super) fn rgb_bytes(channel: Channel, pixels: &[[u32; 4]]) -> Vec<u8> {
    match channel.values() {
        Values::Identifier => pixels
            .iter()
            .flat_map(|&[id, ..]| identifier_color(id).map(|it| to_byte(srgb_curve(it))))
            .collect(),
        Values::Color => rgb_bytes_of_colors(pixels, 0.0),
        Values::Direction => rgb_from_range(pixels, 3, [-1.0, 1.0]),
        Values::Measurement => {
            let count = channel.components().len();
            rgb_from_range(pixels, count, finite_range(pixels, count))
        }
        Values::Count => {
            let values = || pixels.iter().map(|&[count, ..]| f64::from(count));
            let low = values().reduce(f64::min).unwrap_or_default();
            let high = values().reduce(f64::max).unwrap_or_default();
            let byte = |value| [to_byte((value - low) / (high - low)); 3];
            values().flat_map(byte).collect()
        }
    }
}

pub(super) fn rgb_bytes_of_colors(pixels: &[[u32; 4]], exposure: f32) -> Vec<u8> {
    let scale = f64::from(exposure).exp2();
    let byte = |bits: u32| to_byte(srgb_curve(f64::from(f32::from_bits(bits)) * scale));
    let color = |&[red, green, blue, _]: &[u32; 4]| [byte(red), byte(green), byte(blue)];
    pixels.iter().flat_map(color).collect()
}

fn srgb_curve(value: f64) -> f64 {
    if value <= 0.003_130_8 {
        12.92 * value
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

fn identifier_color(id: u32) -> [f64; 3] {
    IDENTIFIER_COLORS.color(id).unwrap_or([0.0; 3])
}

fn finite_range(pixels: &[[u32; 4]], count: usize) -> [f64; 2] {
    let values = pixels.iter().flat_map(|pixel| &pixel[..count]);
    let finite = values
        .map(|&bits| f64::from(f32::from_bits(bits)))
        .filter(|value| value.is_finite());
    finite
        .map(|value| [value, value])
        .reduce(|[low, high], [value, _]| [low.min(value), high.max(value)])
        .unwrap_or([0.0; 2])
}

fn rgb_from_range(pixels: &[[u32; 4]], count: usize, [low, high]: [f64; 2]) -> Vec<u8> {
    let byte = |bits: u32| {
        let value = f64::from(f32::from_bits(bits));
        to_byte((value - low) / (high - low))
    };
    let color = |&[x, y, z, _]: &[u32; 4]| match count {
        1 => [byte(x); 3],
        2 => [byte(x), byte(y), 0],
        _ => [byte(x), byte(y), byte(z)],
    };
    pixels.iter().flat_map(color).collect()
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is between 0 and 255, or it is not a number, which becomes 0"
)]
fn to_byte(fraction: f64) -> u8 {
    (fraction.clamp(0.0, 1.0) * WHITE).round() as u8
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{identifier_color, rgb_bytes};
    use crate::render::Channel;

    fn pixel(values: [f32; 3]) -> [u32; 4] {
        let [x, y, z] = values.map(f32::to_bits);
        [x, y, z, 1]
    }

    #[test]
    fn rgb_bytes_maps_directions_from_minus_one_to_one() {
        let pixels = [pixel([-1.0, 0.0, 0.25]), pixel([0.5, -0.5, 0.0])];
        for channel in [Channel::NormalShading, Channel::Tangent] {
            let bytes = rgb_bytes(channel, &pixels);
            assert_eq!(bytes, [0, 128, 159, 191, 64, 128], "{channel}");
        }
    }

    #[test]
    fn rgb_bytes_maps_measurements_from_the_smallest_to_the_largest_finite_value() {
        let depths = [3.0, 2.0, 4.0, f32::INFINITY, f32::NEG_INFINITY, f32::NAN];
        let pixels = depths.map(|depth| pixel([depth, 9.0, 9.0]));
        let grey: Vec<u8> = [128, 0, 255, 255, 0, 0]
            .iter()
            .flat_map(|&g| [g; 3])
            .collect();
        assert_eq!(rgb_bytes(Channel::Depth, &pixels), grey);

        let pixels = [pixel([0.0, 1.0, 9.0]), pixel([4.0, 3.0, 9.0])];
        assert_eq!(rgb_bytes(Channel::Uv, &pixels), [0, 64, 0, 255, 191, 0]);

        let pixels = [pixel([-f32::MAX, 0.0, f32::MAX])];
        assert_eq!(rgb_bytes(Channel::Position, &pixels), [0, 128, 255]);
    }

    #[test]
    fn rgb_bytes_maps_counts_from_the_smallest_to_the_largest() {
        let pixels = [[1, 9, 9, 9], [3, 9, 9, 9], [2, 9, 9, 9]];
        let grey = [0, 0, 0, 255, 255, 255, 128, 128, 128];
        assert_eq!(rgb_bytes(Channel::Invalid, &pixels), grey);
        assert_eq!(rgb_bytes(Channel::Samples, &pixels[..1]), [0; 3]);
    }

    #[test]
    fn rgb_bytes_shows_a_missing_surface_as_white_when_no_depth_differs() {
        let nothing = pixel([f32::INFINITY, 0.0, 0.0]);
        assert_eq!(rgb_bytes(Channel::Depth, &[nothing]), [255; 3]);
        let bytes = rgb_bytes(Channel::Depth, &[nothing, pixel([2.0, 0.0, 0.0])]);
        assert_eq!(bytes, [255, 255, 255, 0, 0, 0]);
    }

    #[test]
    fn rgb_bytes_gives_the_first_identifiers_their_colors_and_none_black() {
        let pixels: Vec<[u32; 4]> = (0..200).map(|id| [id, 0, 0, 0]).collect();
        let bytes = rgb_bytes(Channel::Object, &pixels);
        let (colors, rest) = bytes.as_chunks::<3>();
        assert_eq!(rest, []);
        assert_eq!(
            colors[..5],
            [
                [0, 0, 0],
                [67, 94, 136],
                [117, 147, 33],
                [158, 79, 150],
                [40, 167, 154]
            ]
        );
        assert_eq!(colors.iter().collect::<HashSet<_>>().len(), 200);
        assert_eq!(rgb_bytes(Channel::Object, &pixels[7..8]), colors[7]);
    }

    fn perceived([red, green, blue]: [f64; 3]) -> [f64; 3] {
        let long = 0.412_221_470_8 * red + 0.536_332_536_3 * green + 0.051_445_992_9 * blue;
        let medium = 0.211_903_498_2 * red + 0.680_699_545_1 * green + 0.107_396_956_6 * blue;
        let short = 0.088_302_461_9 * red + 0.281_718_837_6 * green + 0.629_978_700_5 * blue;
        let [long, medium, short] = [long, medium, short].map(f64::cbrt);
        [
            0.210_454_255_3 * long + 0.793_617_785_0 * medium - 0.004_072_046_8 * short,
            1.977_998_495_1 * long - 2.428_592_205_0 * medium + 0.450_593_709_9 * short,
            0.025_904_037_1 * long + 0.782_771_766_2 * medium - 0.808_675_766_0 * short,
        ]
    }

    #[test]
    fn identifier_color_differs_clearly_between_the_first_identifiers() {
        let colors: Vec<[f64; 3]> = (1..=256)
            .map(|id| perceived(identifier_color(id)))
            .collect();
        let distance = |a: &[f64; 3], b: &[f64; 3]| {
            let squares = [0, 1, 2].map(|axis| (a[axis] - b[axis]).powi(2));
            squares.iter().sum::<f64>().sqrt()
        };
        let smallest = |count: usize| {
            let pairs = (0..count).flat_map(|first| (0..first).map(move |second| (first, second)));
            pairs
                .map(|(first, second)| distance(&colors[first], &colors[second]))
                .fold(f64::INFINITY, f64::min)
        };
        let neighbours = colors.windows(2).map(|pair| distance(&pair[0], &pair[1]));
        let neighbours = neighbours.fold(f64::INFINITY, f64::min);
        let [few, more] = [16, 32].map(smallest);
        println!("smallest differences {few} of 16, {more} of 32, {neighbours} of neighbours");
        assert!(few > 0.08 && more > 0.045 && neighbours > 0.12);
    }

    #[test]
    fn rgb_bytes_shows_the_colors_of_a_material_as_colors() {
        let pixels = [pixel([0.5, 0.0, 1.0]), pixel([0.18, 7.0, -1.0])];
        for channel in [Channel::BaseColor, Channel::Emission] {
            let bytes = rgb_bytes(channel, &pixels);
            assert_eq!(bytes, [188, 0, 255, 118, 255, 0], "{channel}");
        }
    }
}
