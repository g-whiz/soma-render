use std::sync::LazyLock;

use super::mitsuba3::D65_TABLE;
use crate::math::Affine3;
use crate::render::grid::{cell, mix};

pub(super) const SHORTEST_WAVELENGTH: f64 = 360.0;
pub(super) const LONGEST_WAVELENGTH: f64 = 830.0;

const DAYLIGHT_SAMPLES: u16 = 95;
const DAYLIGHT_SPACING: f64 = 5.0;
const REC_709_PRIMARIES: [[f64; 2]; 3] = [[0.64, 0.33], [0.30, 0.60], [0.15, 0.06]];

struct Lobe {
    height: f64,
    centre: f64,
    inverse_width_below: f64,
    inverse_width_above: f64,
}

const X_LOBES: [Lobe; 3] = [
    lobe(0.362, 442.0, 0.0624, 0.0374),
    lobe(1.056, 599.8, 0.0264, 0.0323),
    lobe(-0.065, 501.1, 0.0490, 0.0382),
];
const Y_LOBES: [Lobe; 2] = [
    lobe(0.821, 568.8, 0.0213, 0.0247),
    lobe(0.286, 530.9, 0.0613, 0.0322),
];
const Z_LOBES: [Lobe; 2] = [
    lobe(1.217, 437.0, 0.0845, 0.0278),
    lobe(0.681, 459.0, 0.0385, 0.0725),
];

const fn lobe(
    height: f64,
    centre: f64,
    inverse_width_below: f64,
    inverse_width_above: f64,
) -> Lobe {
    Lobe {
        height,
        centre,
        inverse_width_below,
        inverse_width_above,
    }
}

impl Lobe {
    fn at(&self, wavelength: f64) -> f64 {
        let inverse_width = if wavelength < self.centre {
            self.inverse_width_below
        } else {
            self.inverse_width_above
        };
        let distance = (wavelength - self.centre) * inverse_width;
        self.height * (-0.5 * distance * distance).exp()
    }
}

pub(super) fn color_matching(wavelength: f64) -> [f64; 3] {
    let sum = |lobes: &[Lobe]| lobes.iter().map(|lobe| lobe.at(wavelength)).sum();
    [sum(&X_LOBES), sum(&Y_LOBES), sum(&Z_LOBES)]
}

pub(super) fn position(wavelength: f64) -> f64 {
    (wavelength - SHORTEST_WAVELENGTH) / (LONGEST_WAVELENGTH - SHORTEST_WAVELENGTH)
}

fn tabulated_daylight(wavelength: f64) -> f64 {
    let (index, fraction) = cell(position(wavelength), DAYLIGHT_SAMPLES);
    mix(D65_TABLE[index], D65_TABLE[index + 1], fraction)
}

pub(super) struct Node {
    pub(super) wavelength: f64,
    pub(super) daylight: f64,
    pub(super) luminance_weight: f64,
    pub(super) rgb_weight: [f64; 3],
}

pub(super) struct Film {
    xyz_to_rgb: Affine3,
    daylight_scale: f64,
    nodes: Vec<Node>,
}

impl Film {
    pub(super) fn shared() -> &'static Self {
        static FILM: LazyLock<Film> = LazyLock::new(Film::new);
        &FILM
    }

    fn new() -> Self {
        let samples: Vec<(f64, f64)> = quadrature().collect();
        let mut white = [0.0; 3];
        for &(wavelength, width) in &samples {
            let power = tabulated_daylight(wavelength) * width;
            for (sum, response) in white.iter_mut().zip(color_matching(wavelength)) {
                *sum += response * power;
            }
        }
        let daylight_scale = white[1].recip();
        let xyz_to_rgb = xyz_to_rgb(white.map(|component| component * daylight_scale));
        let nodes = samples
            .into_iter()
            .map(|(wavelength, width)| {
                let weight = color_matching(wavelength).map(|response| response * width);
                Node {
                    wavelength,
                    daylight: daylight_scale * tabulated_daylight(wavelength),
                    luminance_weight: weight[1],
                    rgb_weight: xyz_to_rgb.apply_linear(weight),
                }
            })
            .collect();
        Self {
            xyz_to_rgb,
            daylight_scale,
            nodes,
        }
    }

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "no kernel receives the constants of the film, so only the tests read them"
        )
    )]
    pub(in crate::render) fn xyz_to_rgb(&self) -> &Affine3 {
        &self.xyz_to_rgb
    }

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "no kernel receives the constants of the film, so only the tests read them"
        )
    )]
    pub(in crate::render) fn daylight(&self, wavelength: f64) -> f64 {
        self.daylight_scale * tabulated_daylight(wavelength)
    }

    pub(super) fn nodes(&self) -> &[Node] {
        &self.nodes
    }
}

fn quadrature() -> impl Iterator<Item = (f64, f64)> {
    let mut breaks: Vec<f64> = (0..DAYLIGHT_SAMPLES)
        .map(|sample| SHORTEST_WAVELENGTH + f64::from(sample) * DAYLIGHT_SPACING)
        .chain(X_LOBES.iter().map(|lobe| lobe.centre))
        .chain(Y_LOBES.iter().map(|lobe| lobe.centre))
        .chain(Z_LOBES.iter().map(|lobe| lobe.centre))
        .collect();
    breaks.sort_by(f64::total_cmp);
    let shift = 0.6_f64.sqrt();
    let intervals: Vec<[f64; 2]> = breaks.array_windows().copied().collect();
    intervals.into_iter().flat_map(move |[start, end]| {
        let half = 0.5 * (end - start);
        [(-shift, 5.0), (0.0, 8.0), (shift, 5.0)]
            .map(|(offset, weight)| (start + half * (1.0 + offset), weight / 9.0 * half))
    })
}

fn xyz_to_rgb(white: [f64; 3]) -> Affine3 {
    let columns = REC_709_PRIMARIES.map(|[x, y]| [x / y, 1.0, (1.0 - x - y) / y]);
    let amounts = from_columns(columns).inverse().apply_linear(white);
    let [red, green, blue] = columns;
    from_columns([
        red.map(|component| component * amounts[0]),
        green.map(|component| component * amounts[1]),
        blue.map(|component| component * amounts[2]),
    ])
    .inverse()
}

pub(super) fn from_columns([x_axis, y_axis, z_axis]: [[f64; 3]; 3]) -> Affine3 {
    Affine3 {
        x_axis,
        y_axis,
        z_axis,
        translation: [0.0; 3],
    }
}

#[cfg(test)]
mod tests {
    use super::{D65_TABLE, Film, color_matching};
    use crate::render::spectrum::pbrt4::CIE_ILLUM_D6500;
    use crate::render::spectrum::reference;

    fn largest(values: impl IntoIterator<Item = f64>) -> f64 {
        values.into_iter().map(f64::abs).fold(0.0, f64::max)
    }

    fn pbrt_daylight(nm: f64) -> f64 {
        CIE_ILLUM_D6500
            .windows(2)
            .zip((0..94).map(|interval| 360.0 + 5.0 * f64::from(interval)))
            .find(|&(_, start)| nm <= start + 5.0)
            .map(|(pair, start)| pair[0] + (pair[1] - pair[0]) * (nm - start) / 5.0)
            .unwrap()
    }

    #[test]
    fn daylight_table_matches_the_one_of_pbrt() {
        const TOLERANCE: f64 = 4.0e-5;
        let error = largest(D65_TABLE.iter().zip(CIE_ILLUM_D6500).map(|(a, b)| a - b));
        println!("largest difference {error:e}, margin {}", TOLERANCE / error);
        assert!(error * 8.0 <= TOLERANCE, "{error:e}");
        assert_eq!(D65_TABLE[40], 100.0);
    }

    #[test]
    fn daylight_has_the_published_chromaticity() {
        let [x, y, z] = reference::xyz(|nm| Film::shared().daylight(nm), 100);
        let sum = x + y + z;
        println!("x {} y {}", x / sum, y / sum);
        assert!((x / sum - 0.3127).abs() < 5.0e-4 && (y / sum - 0.3290).abs() < 5.0e-4);
    }

    #[test]
    fn daylight_is_white() {
        const TOLERANCE: f64 = 1.0e-6;
        let film = Film::shared();
        let own = reference::rgb(|nm| film.daylight(nm), 100);
        let scale = film.daylight(560.0) / pbrt_daylight(560.0);
        let other = reference::rgb(|nm| scale * pbrt_daylight(nm), 100);
        for rgb in [own, other] {
            let error = largest(rgb.map(|component| component - 1.0));
            println!(
                "{rgb:?}, largest error {error:e}, margin {}",
                TOLERANCE / error
            );
            assert!(error * 8.0 <= TOLERANCE, "{rgb:?}");
        }
    }

    #[test]
    fn flat_reflectance_under_daylight_is_neutral() {
        const TOLERANCE: f64 = 1.0e-6;
        let film = Film::shared();
        for reflectance in [0.0, 0.18, 0.5, 1.0] {
            let rgb = reference::rgb(|nm| reflectance * film.daylight(nm), 100);
            let error = largest(rgb.map(|component| component - reflectance));
            println!("{reflectance}: {rgb:?}, largest error {error:e}");
            assert!(error * 8.0 <= TOLERANCE, "{rgb:?}");
        }
    }

    #[test]
    fn xyz_to_rgb_maps_each_primary_to_its_own_component() {
        const TOLERANCE: f64 = 1.0e-14;
        for (index, [x, y]) in [[0.64, 0.33], [0.3, 0.6], [0.15, 0.06]]
            .into_iter()
            .enumerate()
        {
            let rgb = Film::shared()
                .xyz_to_rgb()
                .apply_linear([x, y, 1.0 - x - y]);
            assert!(rgb[index] > 0.0);
            for other in [(index + 1) % 3, (index + 2) % 3] {
                assert!(rgb[other].abs() * 8.0 <= TOLERANCE, "{rgb:?}");
            }
        }
    }

    #[test]
    fn color_matching_is_close_to_the_standard_observer() {
        for (nm, expected, tolerances) in [
            (400.0, [0.0143, 0.0004, 0.0679], [0.004, 0.002, 0.011]),
            (420.0, [0.1344, 0.0040, 0.6456], [0.011, 0.003, 0.014]),
            (450.0, [0.3362, 0.0380, 1.7721], [0.012, 0.007, 0.014]),
            (480.0, [0.0956, 0.1390, 0.8130], [0.008, 0.001, 0.006]),
            (500.0, [0.0049, 0.3230, 0.2720], [0.004, 0.008, 0.002]),
            (520.0, [0.0633, 0.7100, 0.0782], [0.010, 0.005, 0.011]),
            (550.0, [0.4334, 0.9950, 0.0087], [0.001, 0.001, 0.001]),
            (600.0, [1.0622, 0.6310, 0.0008], [0.010, 0.005, 0.002]),
            (650.0, [0.2835, 0.1070, 0.0000], [0.001, 0.005, 0.001]),
        ] {
            let actual = color_matching(nm);
            let errors = [0, 1, 2].map(|index| actual[index] - expected[index]);
            println!("{nm} nm: errors {errors:.5?}, tolerances {tolerances:?}");
            for (error, tolerance) in errors.into_iter().zip(tolerances) {
                assert!(error.abs() <= tolerance, "{nm} nm: {actual:?}");
            }
        }
    }

    #[test]
    fn nodes_integrate_the_luminance_of_a_flat_spectrum() {
        const TOLERANCE: f64 = 1.0e-9;
        let expected = reference::xyz(|_| 1.0, 100)[1];
        let nodes = Film::shared().nodes();
        let actual: f64 = nodes.iter().map(|node| node.luminance_weight).sum();
        let error = (actual / expected - 1.0).abs();
        println!("relative error {error:e}, margin {}", TOLERANCE / error);
        assert!(error * 8.0 <= TOLERANCE, "{actual} {expected}");
    }

    #[test]
    fn equal_energy_is_not_neutral() {
        let [r, g, b] = reference::rgb(|_| 1.0, 100);
        println!("equal energy, relative to green: {} 1 {}", r / g, b / g);
        assert!(r > 1.1 * g && g > 1.02 * b, "{r} {g} {b}");
    }
}
