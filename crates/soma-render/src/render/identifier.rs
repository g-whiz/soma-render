use super::grid::round;

const FRACTION_OF_32_BITS: f64 = 1.0 / 4_294_967_296.0;

pub(crate) struct IdentifierColors {
    steps: [u32; 3],
    saturation: Range,
    brightness: Range,
}

struct Range {
    start: f64,
    length: f64,
}

pub(crate) const IDENTIFIER_COLORS: IdentifierColors = IdentifierColors {
    steps: [0x9E37_79B9, 0x7F18_285B, 0x1103_376F],
    saturation: Range {
        start: 0.6,
        length: 0.35,
    },
    brightness: Range {
        start: 0.2,
        length: 0.7,
    },
};

impl IdentifierColors {
    pub(crate) fn color(&self, id: u32) -> Option<[f64; 3]> {
        if id == 0 {
            return None;
        }
        let [hue, saturation, brightness] = self
            .steps
            .map(|step| f64::from(id.wrapping_mul(step)) * FRACTION_OF_32_BITS);
        let saturation = self.saturation.at(saturation);
        let brightness = self.brightness.at(brightness);
        Some([5.0, 3.0, 1.0].map(|start| {
            let ramp = (6.0 * hue + start) % 6.0;
            brightness * (1.0 - saturation * ramp.min(4.0 - ramp).clamp(0.0, 1.0))
        }))
    }

    pub(super) fn shader_steps(&self) -> [u32; 3] {
        self.steps
    }

    pub(super) fn shader_ranges(&self) -> [f32; 4] {
        let [saturation, brightness] = [&self.saturation, &self.brightness];
        [
            saturation.start,
            saturation.length,
            brightness.start,
            brightness.length,
        ]
        .map(round)
    }
}

impl Range {
    fn at(&self, fraction: f64) -> f64 {
        self.start + self.length * fraction
    }
}
