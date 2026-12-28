use std::fs;
use std::path::Path;

use super::{
    COSINE_ENTRIES, INDEX_ENTRIES, MIRROR, PLANE, ROUGHNESS_ENTRIES, SIDES, SMALLEST_WIDTH, Side,
};
use crate::render::grid::{axis, count, round};

const RADIAL_SAMPLES: u16 = 512;
const AZIMUTH_SAMPLES: u16 = 32;
const LOST_AZIMUTH_SAMPLES: u16 = 64;
const SMALLEST_COSINE: f64 = 1.0e-7;

pub(super) struct Generator {
    azimuths: Vec<[f64; 2]>,
    lost_azimuths: Vec<[f64; 2]>,
}

fn azimuths(samples: u16) -> Vec<[f64; 2]> {
    let [mut cosine, mut sine] = [0.0_f64, 1.0_f64];
    for _ in 0..samples.ilog2() {
        let half = f64::midpoint(1.0, cosine).sqrt();
        [cosine, sine] = [half, sine / (2.0 * half)];
    }
    let step = [cosine * cosine - sine * sine, 2.0 * cosine * sine];
    (0..samples)
        .scan([cosine, sine], |next, _| {
            let current = *next;
            *next = [
                current[0] * step[0] - current[1] * step[1],
                current[1] * step[0] + current[0] * step[1],
            ];
            Some(current)
        })
        .collect()
}

impl Generator {
    pub(super) fn new() -> Self {
        Self {
            azimuths: azimuths(AZIMUTH_SAMPLES),
            lost_azimuths: azimuths(LOST_AZIMUTH_SAMPLES),
        }
    }

    pub(super) fn entry(&self, cosine: u16, roughness: u16, index: u16) -> f32 {
        let [cosine, roughness, index_term] = place(cosine, roughness, index);
        round(self.albedo(cosine, roughness, index_term))
    }

    pub(super) fn lost_entry(&self, side: Side, cosine: u16, roughness: u16, index: u16) -> f32 {
        if index == INDEX_ENTRIES - 1 {
            return 1.0 - self.entry(cosine, roughness, index);
        }
        let [cosine, roughness, index_term] = place(cosine, roughness, index);
        round(self.lost(side, cosine, roughness, index_term))
    }

    fn mean_over_normals(
        azimuths: &[[f64; 2]],
        cosine: f64,
        width: f64,
        value: impl Fn(f64, [f64; 2]) -> f64,
    ) -> f64 {
        let sine = (1.0 - cosine * cosine).sqrt();
        let stretch = (width * width * sine * sine + cosine * cosine).sqrt();
        let (tilt, height) = (width * sine / stretch, cosine / stretch);
        let mut sum = 0.0;
        for sample in 0..RADIAL_SAMPLES {
            let share = (f64::from(sample) + 0.5) / f64::from(RADIAL_SAMPLES);
            let descent = (1.0 + height) * share;
            let rim = (descent * (2.0 - descent)).sqrt();
            for &[azimuth_cosine, azimuth_sine] in azimuths {
                let x = width * (tilt + rim * azimuth_cosine);
                let y = width * rim * azimuth_sine;
                let z = (1.0 + height) * (1.0 - share);
                let length = (x * x + y * y + z * z).sqrt();
                sum += value((sine * x + cosine * z) / length, [z, length]);
            }
        }
        sum / (f64::from(RADIAL_SAMPLES) * f64::from(u32::try_from(azimuths.len()).unwrap()))
    }

    fn albedo(&self, cosine: f64, roughness: f64, index_term: f64) -> f64 {
        if index_term <= 0.0 {
            return 0.0;
        }
        let width = (roughness * roughness).max(SMALLEST_WIDTH);
        let cosine = cosine.max(SMALLEST_COSINE);
        let shadow_out = shadowing(cosine, width);
        Self::mean_over_normals(&self.azimuths, cosine, width, |facing, [z, length]| {
            let cosine_in = 2.0 * facing * z / length - cosine;
            if cosine_in > 0.0 {
                let shadow_in = shadowing(cosine_in, width);
                fresnel(facing.min(1.0), index_term) * (1.0 + shadow_out)
                    / (1.0 + shadow_out + shadow_in)
            } else {
                0.0
            }
        })
    }

    fn lost(&self, side: Side, cosine: f64, roughness: f64, index_term: f64) -> f64 {
        let term = match side {
            Side::Outside => index_term,
            Side::Inside => -index_term,
        };
        let width = (roughness * roughness).max(SMALLEST_WIDTH);
        let cosine = cosine.max(SMALLEST_COSINE);
        let shadow_out = shadowing(cosine, width);
        Self::mean_over_normals(&self.lost_azimuths, cosine, width, |facing, [z, length]| {
            let cosine_in = 2.0 * facing * z / length - cosine;
            let lost_reflection = if cosine_in > 0.0 {
                let shadow_in = shadowing(cosine_in, width);
                shadow_in / (1.0 + shadow_out + shadow_in)
            } else {
                1.0
            };
            let Some([ratio, inside]) = refraction(facing.min(1.0), term) else {
                return lost_reflection;
            };
            let depth = cosine / ratio + (inside - facing / ratio) * z / length;
            let lost_refraction = if depth > 0.0 {
                let stretch = (width * width * (1.0 - depth * depth) + depth * depth).sqrt();
                let sum = stretch + depth;
                width * width * (1.0 - depth * depth) / (sum * sum)
            } else {
                1.0
            };
            let reflected = fresnel(facing.min(1.0), term);
            reflected * lost_reflection + (1.0 - reflected) * lost_refraction
        })
    }
}

fn place(cosine: u16, roughness: u16, index: u16) -> [f64; 3] {
    let root = axis(cosine, COSINE_ENTRIES);
    let index_root = axis(index, INDEX_ENTRIES);
    let squared = index_root * index_root;
    [
        root * root,
        axis(roughness, ROUGHNESS_ENTRIES),
        squared * squared,
    ]
}

fn refraction(cosine: f64, term: f64) -> Option<[f64; 2]> {
    if term.abs() >= 1.0 {
        return None;
    }
    let ratio = (1.0 + term) / (1.0 - term);
    let squared = 1.0 - (1.0 - cosine * cosine) / (ratio * ratio);
    (squared > 0.0).then(|| [ratio, squared.sqrt()])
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
    integral(row, |albedo| 1.0 - f64::from(albedo))
}

pub(super) fn lost_integral(row: &[f32]) -> f32 {
    integral(row, f64::from)
}

fn integral(row: &[f32], value: impl Fn(f32) -> f64) -> f32 {
    let mut sum = 0.0;
    for (entry, pair) in (0..COSINE_ENTRIES).zip(row.windows(2)) {
        let [low, high] = [entry, entry + 1].map(|entry| axis(entry, COSINE_ENTRIES));
        let power = |exponent: u8| {
            let raise = |base: f64| (0..exponent).fold(1.0, |product, _| product * base);
            raise(high) - raise(low)
        };
        let whole = power(4);
        let upper = (0.8 * power(5) - low * whole) / (high - low);
        let [first, second] = [value(pair[0]), value(pair[1])];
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
    let entries = || {
        (0..INDEX_ENTRIES).flat_map(|index| {
            (0..ROUGHNESS_ENTRIES).flat_map(move |roughness| {
                (0..COSINE_ENTRIES).map(move |cosine| (cosine, roughness, index))
            })
        })
    };
    let directional: Vec<f32> = entries()
        .map(|(cosine, roughness, index)| generator.entry(cosine, roughness, index))
        .collect();
    let lost: Vec<f32> = [Side::Outside, Side::Inside]
        .into_iter()
        .flat_map(|side| entries().map(move |entry| (side, entry)))
        .map(|(side, (cosine, roughness, index))| {
            generator.lost_entry(side, cosine, roughness, index)
        })
        .collect();
    let integrals = |table: &[f32], integral: fn(&[f32]) -> f32| -> Vec<f32> {
        table.chunks(count(COSINE_ENTRIES)).map(integral).collect()
    };
    write(
        "directional.bin",
        &[COSINE_ENTRIES, ROUGHNESS_ENTRIES, INDEX_ENTRIES],
        &directional[PLANE..],
    );
    write(
        "diffuse_integral.bin",
        &[ROUGHNESS_ENTRIES, INDEX_ENTRIES],
        &integrals(&directional, diffuse_integral),
    );
    for (name, table) in ["lost_outside.bin", "lost_inside.bin"]
        .iter()
        .zip(lost.chunks(MIRROR + PLANE))
    {
        write(
            name,
            &[COSINE_ENTRIES, ROUGHNESS_ENTRIES, INDEX_ENTRIES],
            &table[..MIRROR],
        );
    }
    write(
        "lost_integral.bin",
        &[ROUGHNESS_ENTRIES, INDEX_ENTRIES, SIDES],
        &integrals(&lost, lost_integral),
    );
}
