use crate::render::{Channel, Values};

const WHITE: f64 = 255.0;
const DARKEST_COLOR: u8 = 0x40;

pub(super) fn rgb_bytes(channel: Channel, pixels: &[[u32; 4]]) -> Vec<u8> {
    match channel.values() {
        Values::Identifier => pixels
            .iter()
            .flat_map(|&[id, ..]| random_color(id))
            .collect(),
        Values::Direction => rgb_from_range(pixels, 3, [-1.0, 1.0]),
        Values::Measurement => {
            let count = channel.components().len();
            rgb_from_range(pixels, count, finite_range(pixels, count))
        }
    }
}

fn random_color(id: u32) -> [u8; 3] {
    if id == 0 {
        return [0; 3];
    }
    let mut hash = id;
    hash = (hash ^ (hash >> 16)).wrapping_mul(0x85EB_CA6B);
    hash = (hash ^ (hash >> 13)).wrapping_mul(0xC2B2_AE35);
    hash ^= hash >> 16;
    let [red, green, blue, _] = hash.to_le_bytes();
    [red, green, blue].map(|component| component | DARKEST_COLOR)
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

    use super::rgb_bytes;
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
    fn rgb_bytes_shows_a_missing_surface_as_white_when_no_depth_differs() {
        let nothing = pixel([f32::INFINITY, 0.0, 0.0]);
        assert_eq!(rgb_bytes(Channel::Depth, &[nothing]), [255; 3]);
        let bytes = rgb_bytes(Channel::Depth, &[nothing, pixel([2.0, 0.0, 0.0])]);
        assert_eq!(bytes, [255, 255, 255, 0, 0, 0]);
    }

    #[test]
    fn rgb_bytes_gives_each_identifier_a_color_and_none_black() {
        let pixels: Vec<[u32; 4]> = (0..200).map(|id| [id, 0, 0, 0]).collect();
        let bytes = rgb_bytes(Channel::Object, &pixels);
        let (colors, rest) = bytes.as_chunks::<3>();
        assert_eq!(rest, []);
        assert_eq!(colors[0], [0; 3]);
        assert!(colors[1..].iter().flatten().all(|&byte| byte >= 64));
        assert_eq!(colors.iter().collect::<HashSet<_>>().len(), 200);
        assert_eq!(rgb_bytes(Channel::Object, &pixels[7..8]), colors[7]);
    }
}
