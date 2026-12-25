use std::fs;
use std::path::Path;

use super::{COSINE_ENTRIES, INDEX_ENTRIES, PLANE, ROUGHNESS_ENTRIES};
use crate::render::grid::{axis, count, round};

const RADIAL_SAMPLES: u16 = 512;
const AZIMUTH_SAMPLES: u16 = 32;
const SMALLEST_WIDTH: f64 = 1.0e-3;
const SMALLEST_COSINE: f64 = 1.0e-7;

pub(super) struct Generator {
    azimuths: Vec<[f64; 2]>,
}

impl Generator {
    pub(super) fn new() -> Self {
        let [mut cosine, mut sine] = [0.0_f64, 1.0_f64];
        for _ in 0..AZIMUTH_SAMPLES.ilog2() {
            let half = f64::midpoint(1.0, cosine).sqrt();
            [cosine, sine] = [half, sine / (2.0 * half)];
        }
        let step = [cosine * cosine - sine * sine, 2.0 * cosine * sine];
        let azimuths = (0..AZIMUTH_SAMPLES)
            .scan([cosine, sine], |next, _| {
                let current = *next;
                *next = [
                    current[0] * step[0] - current[1] * step[1],
                    current[1] * step[0] + current[0] * step[1],
                ];
                Some(current)
            })
            .collect();
        Self { azimuths }
    }

    pub(super) fn entry(&self, cosine: u16, roughness: u16, index: u16) -> f32 {
        let root = axis(cosine, COSINE_ENTRIES);
        let index_root = axis(index, INDEX_ENTRIES);
        let squared = index_root * index_root;
        round(self.albedo(
            root * root,
            axis(roughness, ROUGHNESS_ENTRIES),
            squared * squared,
        ))
    }

    fn albedo(&self, cosine: f64, roughness: f64, index_term: f64) -> f64 {
        if index_term <= 0.0 {
            return 0.0;
        }
        let width = (roughness * roughness).max(SMALLEST_WIDTH);
        let cosine = cosine.max(SMALLEST_COSINE);
        let sine = (1.0 - cosine * cosine).sqrt();
        let stretch = (width * width * sine * sine + cosine * cosine).sqrt();
        let (tilt, height) = (width * sine / stretch, cosine / stretch);
        let shadow_out = shadowing(cosine, width);
        let mut sum = 0.0;
        for sample in 0..RADIAL_SAMPLES {
            let share = (f64::from(sample) + 0.5) / f64::from(RADIAL_SAMPLES);
            let descent = (1.0 + height) * share;
            let rim = (descent * (2.0 - descent)).sqrt();
            for &[azimuth_cosine, azimuth_sine] in &self.azimuths {
                let x = width * (tilt + rim * azimuth_cosine);
                let y = width * rim * azimuth_sine;
                let z = (1.0 + height) * (1.0 - share);
                let length = (x * x + y * y + z * z).sqrt();
                let facing = (sine * x + cosine * z) / length;
                let cosine_in = 2.0 * facing * z / length - cosine;
                if cosine_in > 0.0 {
                    let shadow_in = shadowing(cosine_in, width);
                    sum += fresnel(facing.min(1.0), index_term) * (1.0 + shadow_out)
                        / (1.0 + shadow_out + shadow_in);
                }
            }
        }
        sum / (f64::from(RADIAL_SAMPLES) * f64::from(AZIMUTH_SAMPLES))
    }
}

fn shadowing(cosine: f64, width: f64) -> f64 {
    let tangent_squared = (1.0 - cosine * cosine).max(0.0) / (cosine * cosine);
    0.5 * ((1.0 + width * width * tangent_squared).sqrt() - 1.0)
}

fn fresnel(cosine: f64, index_term: f64) -> f64 {
    if index_term >= 1.0 {
        return 1.0;
    }
    let index = (1.0 + index_term) / (1.0 - index_term);
    let inside = (1.0 - (1.0 - cosine * cosine) / (index * index)).sqrt();
    let perpendicular = (cosine - index * inside) / (cosine + index * inside);
    let parallel = (index * cosine - inside) / (index * cosine + inside);
    f64::midpoint(perpendicular * perpendicular, parallel * parallel)
}

pub(super) fn diffuse_integral(row: &[f32]) -> f32 {
    let mut sum = 0.0;
    for (entry, pair) in (0..COSINE_ENTRIES).zip(row.windows(2)) {
        let [low, high] = [entry, entry + 1].map(|entry| axis(entry, COSINE_ENTRIES));
        let power = |exponent: u8| {
            let raise = |base: f64| (0..exponent).fold(1.0, |product, _| product * base);
            raise(high) - raise(low)
        };
        let whole = power(4);
        let upper = (0.8 * power(5) - low * whole) / (high - low);
        let [first, second] = [pair[0], pair[1]].map(|albedo| 1.0 - f64::from(albedo));
        sum += (whole - upper) * first + upper * second;
    }
    round(sum)
}

fn write(name: &str, sizes: &[u16], values: &[f32]) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/render/albedo")
        .join(name);
    let sizes = sizes.iter().map(|&size| u32::from(size).to_le_bytes());
    let bytes: Vec<u8> = sizes
        .chain(values.iter().map(|value| value.to_le_bytes()))
        .flatten()
        .collect();
    fs::write(path, bytes).unwrap();
}

#[test]
#[ignore = "this writes the tables to the source tree, and the recipe update-specular-albedo runs it"]
fn write_tables() {
    let generator = Generator::new();
    let mut directional = Vec::new();
    for index in 0..INDEX_ENTRIES {
        for roughness in 0..ROUGHNESS_ENTRIES {
            for cosine in 0..COSINE_ENTRIES {
                directional.push(generator.entry(cosine, roughness, index));
            }
        }
    }
    let diffuse: Vec<f32> = directional
        .chunks(count(COSINE_ENTRIES))
        .map(diffuse_integral)
        .collect();
    write(
        "directional.bin",
        &[COSINE_ENTRIES, ROUGHNESS_ENTRIES, INDEX_ENTRIES],
        &directional[PLANE..],
    );
    write(
        "diffuse_integral.bin",
        &[ROUGHNESS_ENTRIES, INDEX_ENTRIES],
        &diffuse,
    );
}
